//! Category groups in the store: the groups, their members and their
//! budgets (see [`groups`](crate::groups)), plus the parts the backup,
//! restore and Delete all data code in `data.rs` calls.
//!
//! Membership lives in `category_group_members`, not on `categories`, so
//! the protected built-ins can join a group without being updated (their
//! trigger refuses updates). None of these changes takes a restore point;
//! each bumps the data version.

use std::collections::HashMap;

use chrono::NaiveDate;
use sqlx::PgConnection;

use super::data::{IdsByName, UserStore, bump_version, lookup, name_key};
use super::{Result, StoreError, duplicate_or};
use crate::api::{BudgetChange, CategoryGroupChange};
use crate::backup::{Backup, BackupGroup, BackupGroupBudget, category_or_other};
use crate::budgets::BudgetError;
use crate::model::{
    CategoryGroup, CategoryGroupId, CategoryId, GroupBudget, GroupBudgetId, UserId,
    ValidationError, require_name,
};
use crate::money::Money;
use crate::summary::Month;

impl UserStore {
    /// Every group with its categories (members by name ignoring case),
    /// groups by name ignoring case.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn category_groups(&self) -> Result<Vec<CategoryGroup>> {
        let mut conn = self.pool().acquire().await?;
        read_groups(&mut conn, self.user_id()).await
    }

    /// Every group budget entry, by group name ignoring case, then oldest
    /// month first.
    ///
    /// # Errors
    ///
    /// [`StoreError::Database`] on query failure.
    pub async fn group_budgets(&self) -> Result<Vec<GroupBudget>> {
        let rows: Vec<(i64, i64, NaiveDate, i64)> = sqlx::query_as(
            "SELECT b.id, b.group_id, b.start_month, b.amount_cents
             FROM group_budgets b JOIN category_groups g ON g.id = b.group_id
             WHERE b.user_id = $1 ORDER BY lower(g.name), g.id, b.start_month",
        )
        .bind(self.user_id())
        .fetch_all(self.pool())
        .await?;
        Ok(rows
            .into_iter()
            .map(|(id, group, start_month, cents)| GroupBudget {
                id: GroupBudgetId(id),
                group: CategoryGroupId(group),
                start_month,
                amount: Money::from_cents(cents),
            })
            .collect())
    }

    /// Moves `category` (built-ins included) into the group named in
    /// `change` (matched ignoring case; a new name creates the group) or,
    /// with `None`, out of its group. Returns the group it is in now, with
    /// its members. Groups left empty stay.
    ///
    /// # Errors
    ///
    /// [`StoreError::NotFound`] for a missing category (or another user's).
    pub async fn set_category_group(
        &self,
        category: CategoryId,
        change: &CategoryGroupChange,
    ) -> Result<Option<CategoryGroup>> {
        let user = self.user_id();
        let mut tx = self.begin_write().await?;
        let exists: Option<i64> =
            sqlx::query_scalar("SELECT id FROM categories WHERE id = $1 AND user_id = $2")
                .bind(category)
                .bind(user)
                .fetch_optional(&mut *tx)
                .await?;
        if exists.is_none() {
            return Err(StoreError::NotFound {
                kind: "category",
                id: category.0,
            });
        }
        let name = change
            .group
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty());
        let group = if let Some(name) = name {
            sqlx::query(
                "INSERT INTO category_groups (user_id, name) VALUES ($1, $2)
                 ON CONFLICT (user_id, lower(name)) DO NOTHING",
            )
            .bind(user)
            .bind(name)
            .execute(&mut *tx)
            .await?;
            let id: i64 = sqlx::query_scalar(
                "SELECT id FROM category_groups WHERE user_id = $1 AND lower(name) = lower($2)",
            )
            .bind(user)
            .bind(name)
            .fetch_one(&mut *tx)
            .await?;
            sqlx::query(
                "INSERT INTO category_group_members (user_id, category_id, group_id)
                 VALUES ($1, $2, $3)
                 ON CONFLICT (user_id, category_id) DO UPDATE SET group_id = EXCLUDED.group_id",
            )
            .bind(user)
            .bind(category)
            .bind(id)
            .execute(&mut *tx)
            .await?;
            Some(CategoryGroupId(id))
        } else {
            sqlx::query(
                "DELETE FROM category_group_members WHERE user_id = $1 AND category_id = $2",
            )
            .bind(user)
            .bind(category)
            .execute(&mut *tx)
            .await?;
            None
        };
        let groups = read_groups(&mut tx, user).await?;
        bump_version(&mut tx, user).await?;
        tx.commit().await?;
        Ok(group.and_then(|id| groups.into_iter().find(|g| g.id == id)))
    }

    /// Renames a group.
    ///
    /// # Errors
    ///
    /// [`StoreError::Validation`] for a blank name, [`StoreError::Duplicate`]
    /// when another group has the name (ignoring case),
    /// [`StoreError::NotFound`] for a missing group (or another user's).
    pub async fn rename_category_group(
        &self,
        id: CategoryGroupId,
        name: &str,
    ) -> Result<CategoryGroup> {
        let name = require_name(name, "name")?;
        let user = self.user_id();
        let mut tx = self.begin_write().await?;
        let renamed =
            sqlx::query("UPDATE category_groups SET name = $3 WHERE id = $1 AND user_id = $2")
                .bind(id)
                .bind(user)
                .bind(name)
                .execute(&mut *tx)
                .await
                .map_err(|e| duplicate_or(e, "group", name))?
                .rows_affected();
        if renamed == 0 {
            return Err(not_found(id));
        }
        let group = read_groups(&mut tx, user)
            .await?
            .into_iter()
            .find(|g| g.id == id)
            .ok_or_else(|| not_found(id))?;
        bump_version(&mut tx, user).await?;
        tx.commit().await?;
        Ok(group)
    }

    /// Deletes a group and its budget; its categories stay, ungrouped.
    /// Returns the group as it was.
    ///
    /// # Errors
    ///
    /// [`StoreError::NotFound`] for a missing group (or another user's).
    pub async fn delete_category_group(&self, id: CategoryGroupId) -> Result<CategoryGroup> {
        let user = self.user_id();
        let mut tx = self.begin_write().await?;
        let group = read_groups(&mut tx, user)
            .await?
            .into_iter()
            .find(|g| g.id == id)
            .ok_or_else(|| not_found(id))?;
        sqlx::query("DELETE FROM category_groups WHERE id = $1 AND user_id = $2")
            .bind(id)
            .bind(user)
            .execute(&mut *tx)
            .await?;
        bump_version(&mut tx, user).await?;
        tx.commit().await?;
        Ok(group)
    }

    /// Changes one entry of the group's monthly budget, like
    /// [`UserStore::set_budget`] for a category.
    ///
    /// # Errors
    ///
    /// [`StoreError::NotFound`] for a missing group (or another user's), or
    /// when removing an entry that doesn't exist; [`StoreError::Validation`]
    /// with [`BudgetError::Negative`] for an amount below zero.
    pub async fn set_group_budget(
        &self,
        group: CategoryGroupId,
        change: &BudgetChange,
    ) -> Result<Option<GroupBudget>> {
        if change.amount.is_some_and(Money::is_negative) {
            return Err(ValidationError::Budget(BudgetError::Negative).into());
        }
        let user = self.user_id();
        let month = Month::containing(change.from_month).first_day();
        let mut tx = self.begin_write().await?;
        let exists: Option<i64> =
            sqlx::query_scalar("SELECT id FROM category_groups WHERE id = $1 AND user_id = $2")
                .bind(group)
                .bind(user)
                .fetch_optional(&mut *tx)
                .await?;
        if exists.is_none() {
            return Err(not_found(group));
        }
        let saved = if let Some(amount) = change.amount {
            let (id, cents): (i64, i64) = sqlx::query_as(
                "INSERT INTO group_budgets (user_id, group_id, start_month, amount_cents)
                 VALUES ($1, $2, $3, $4)
                 ON CONFLICT (user_id, group_id, start_month)
                     DO UPDATE SET amount_cents = EXCLUDED.amount_cents
                 RETURNING id, amount_cents",
            )
            .bind(user)
            .bind(group)
            .bind(month)
            .bind(amount.cents())
            .fetch_one(&mut *tx)
            .await?;
            Some(GroupBudget {
                id: GroupBudgetId(id),
                group,
                start_month: month,
                amount: Money::from_cents(cents),
            })
        } else {
            let deleted = sqlx::query(
                "DELETE FROM group_budgets WHERE user_id = $1 AND group_id = $2 AND start_month = $3",
            )
            .bind(user)
            .bind(group)
            .bind(month)
            .execute(&mut *tx)
            .await?
            .rows_affected();
            if deleted == 0 {
                return Err(StoreError::NotFound {
                    kind: "budget",
                    id: group.0,
                });
            }
            None
        };
        bump_version(&mut tx, user).await?;
        tx.commit().await?;
        Ok(saved)
    }
}

/// `NotFound` for a group.
fn not_found(id: CategoryGroupId) -> StoreError {
    StoreError::NotFound {
        kind: "group",
        id: id.0,
    }
}

/// `user`'s groups with their members, both by name ignoring case.
async fn read_groups(conn: &mut PgConnection, user: UserId) -> Result<Vec<CategoryGroup>> {
    let groups: Vec<(i64, String)> = sqlx::query_as(
        "SELECT id, name FROM category_groups WHERE user_id = $1 ORDER BY lower(name), id",
    )
    .bind(user)
    .fetch_all(&mut *conn)
    .await?;
    let members: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT m.group_id, m.category_id
         FROM category_group_members m JOIN categories c ON c.id = m.category_id
         WHERE m.user_id = $1 ORDER BY lower(c.name), c.id",
    )
    .bind(user)
    .fetch_all(&mut *conn)
    .await?;
    let mut by_group: HashMap<i64, Vec<CategoryId>> = HashMap::new();
    for (group, category) in members {
        by_group
            .entry(group)
            .or_default()
            .push(CategoryId(category));
    }
    Ok(groups
        .into_iter()
        .map(|(id, name)| CategoryGroup {
            id: CategoryGroupId(id),
            name,
            categories: by_group.remove(&id).unwrap_or_default(),
        })
        .collect())
}

/// Fills `backup.category_groups` and `backup.group_budgets` (members and
/// groups by name ignoring case, budgets by group then month).
pub(super) async fn read_backup_groups(
    conn: &mut PgConnection,
    user: UserId,
    backup: &mut Backup,
) -> Result<()> {
    let groups: Vec<(String, Option<Vec<String>>)> = sqlx::query_as(
        "SELECT g.name,
                array_agg(c.name ORDER BY lower(c.name), c.id) FILTER (WHERE c.id IS NOT NULL)
         FROM category_groups g
         LEFT JOIN category_group_members m ON m.group_id = g.id AND m.user_id = g.user_id
         LEFT JOIN categories c ON c.id = m.category_id
         WHERE g.user_id = $1
         GROUP BY g.id, g.name ORDER BY lower(g.name), g.id",
    )
    .bind(user)
    .fetch_all(&mut *conn)
    .await?;
    backup.category_groups = groups
        .into_iter()
        .map(|(name, categories)| BackupGroup {
            name,
            categories: categories.unwrap_or_default(),
        })
        .collect();
    let budgets: Vec<(String, NaiveDate, i64)> = sqlx::query_as(
        "SELECT g.name, b.start_month, b.amount_cents
         FROM group_budgets b JOIN category_groups g ON g.id = b.group_id
         WHERE b.user_id = $1 ORDER BY lower(g.name), g.id, b.start_month",
    )
    .bind(user)
    .fetch_all(&mut *conn)
    .await?;
    backup.group_budgets = budgets
        .into_iter()
        .map(|(group, start_month, amount)| BackupGroupBudget {
            group,
            start_month,
            amount: Money::from_cents(amount),
        })
        .collect();
    Ok(())
}

/// Inserts the backup's groups, members and group budgets (validated:
/// names unique, categories resolve, one group per category, budgets
/// sound). `categories` are the restored category ids by name.
pub(super) async fn restore_groups(
    conn: &mut PgConnection,
    user: UserId,
    backup: &Backup,
    categories: &IdsByName,
) -> Result<()> {
    let mut groups = IdsByName::new();
    for group in &backup.category_groups {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO category_groups (user_id, name) VALUES ($1, $2) RETURNING id",
        )
        .bind(user)
        .bind(group.name.trim())
        .fetch_one(&mut *conn)
        .await?;
        groups.insert(name_key(&group.name), id);
        let members = group
            .categories
            .iter()
            .map(|name| lookup(categories, category_or_other(name)))
            .collect::<Result<Vec<i64>>>()?;
        sqlx::query(
            "INSERT INTO category_group_members (user_id, category_id, group_id)
             SELECT $1, unnest($2::int8[]), $3",
        )
        .bind(user)
        .bind(&members)
        .bind(id)
        .execute(&mut *conn)
        .await?;
    }
    let rows = &backup.group_budgets;
    let group_ids = rows
        .iter()
        .map(|b| lookup(&groups, &b.group))
        .collect::<Result<Vec<i64>>>()?;
    let months: Vec<NaiveDate> = rows.iter().map(|b| b.start_month).collect();
    let amounts: Vec<i64> = rows.iter().map(|b| b.amount.cents()).collect();
    sqlx::query(
        "INSERT INTO group_budgets (user_id, group_id, start_month, amount_cents)
         SELECT $1, b.group_id, b.start_month, b.amount_cents
         FROM unnest($2::int8[], $3::date[], $4::int8[]) AS b(group_id, start_month, amount_cents)",
    )
    .bind(user)
    .bind(&group_ids)
    .bind(&months)
    .bind(&amounts)
    .execute(&mut *conn)
    .await?;
    Ok(())
}
