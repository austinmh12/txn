//! The sign-in page shared by every interface.
//!
//! The user types the Postgres server's address, a username and a password.
//! [`SignInForm::submit`] checks them and gives [`Credentials`], whose
//! [`connection_string`](Credentials::connection_string) always names port
//! [`PORT`] and the [`DATABASE_NAME`] database. The server address and
//! username can be remembered between launches ([`Remembered`]); the password
//! never is.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Port every connection uses.
pub const PORT: u16 = 5432;

/// Database every connection uses (created on first sign-in if missing).
pub const DATABASE_NAME: &str = "transactions";

/// A checked server address, username and password.
///
/// This is also the body of `POST /api/session`. `Debug` hides the password.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Credentials {
    /// Server host name or IP address, without scheme or port.
    pub host: String,
    /// Postgres user name.
    pub username: String,
    /// Postgres password (may be empty).
    pub password: String,
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credentials")
            .field("host", &self.host)
            .field("username", &self.username)
            .field("password", &"***")
            .finish()
    }
}

impl Credentials {
    /// `postgres://user:password@host:5432/transactions`, with the username
    /// and password percent-encoded.
    #[must_use]
    pub fn connection_string(&self) -> String {
        let user = percent_encode(&self.username);
        let login = if self.password.is_empty() {
            user
        } else {
            format!("{user}:{}", percent_encode(&self.password))
        };
        format!("postgres://{login}@{}:{PORT}/{DATABASE_NAME}", self.host)
    }

    /// The part of these credentials that may be stored.
    #[must_use]
    pub fn remembered(&self) -> Remembered {
        Remembered {
            host: self.host.clone(),
            username: self.username.clone(),
        }
    }
}

/// Server address and username kept between launches when "Remember me" is
/// ticked.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Remembered {
    /// Server address as typed.
    pub host: String,
    /// Postgres user name.
    pub username: String,
}

/// Which sign-in field a [`SignInError`] is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignInField {
    /// The server address.
    Host,
    /// The username.
    Username,
}

/// Why the sign-in form can't be submitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SignInError {
    /// No server address.
    #[error("Enter the database server's address")]
    MissingHost,
    /// The address has a port, path, login or spaces in it.
    #[error("Enter just the server's name or IP address, e.g. localhost")]
    InvalidHost,
    /// No username.
    #[error("Enter a username")]
    MissingUsername,
}

impl SignInError {
    /// The field to highlight.
    #[must_use]
    pub fn field(self) -> SignInField {
        match self {
            Self::MissingHost | Self::InvalidHost => SignInField::Host,
            Self::MissingUsername => SignInField::Username,
        }
    }
}

/// Editable state of the sign-in page.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct SignInForm {
    /// Server address as typed.
    pub host: String,
    /// Username as typed.
    pub username: String,
    /// Password as typed.
    pub password: String,
    /// Whether to remember the address and username after signing in.
    pub remember: bool,
}

impl fmt::Debug for SignInForm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SignInForm")
            .field("host", &self.host)
            .field("username", &self.username)
            .field("password", &"***")
            .field("remember", &self.remember)
            .finish()
    }
}

impl SignInForm {
    /// The form as it opens: filled from `remembered` with "Remember me"
    /// ticked, or blank and unticked.
    #[must_use]
    pub fn new(remembered: Option<Remembered>) -> Self {
        match remembered {
            Some(Remembered { host, username }) => Self {
                host,
                username,
                password: String::new(),
                remember: true,
            },
            None => Self::default(),
        }
    }

    /// The field the cursor should start in: Password when the address and
    /// username are already filled in, otherwise the first blank one.
    #[must_use]
    pub fn first_empty_field(&self) -> SignInFocus {
        if self.host.trim().is_empty() {
            SignInFocus::Host
        } else if self.username.trim().is_empty() {
            SignInFocus::Username
        } else {
            SignInFocus::Password
        }
    }

    /// Checks the form and gives the credentials to connect with.
    ///
    /// The address is trimmed and may be pasted with a `postgres://` or
    /// `postgresql://` prefix or a trailing `/`. The username is trimmed; the
    /// password is used exactly as typed.
    ///
    /// # Errors
    ///
    /// [`SignInError`] for a blank or invalid address or a blank username.
    pub fn submit(&self) -> Result<Credentials, SignInError> {
        let host = normalise_host(&self.host)?;
        let username = self.username.trim();
        if username.is_empty() {
            return Err(SignInError::MissingUsername);
        }
        Ok(Credentials {
            host,
            username: username.to_owned(),
            password: self.password.clone(),
        })
    }

    /// What to store after a successful sign-in with `credentials`: the
    /// address and username when "Remember me" is ticked, `None` (forget
    /// anything stored) when it isn't.
    #[must_use]
    pub fn to_remember(&self, credentials: &Credentials) -> Option<Remembered> {
        self.remember.then(|| credentials.remembered())
    }
}

/// Fields of the sign-in page in tab order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignInFocus {
    /// Server address.
    Host,
    /// Username.
    Username,
    /// Password.
    Password,
    /// "Remember me" checkbox.
    Remember,
}

impl SignInFocus {
    /// The next field, wrapping around.
    #[must_use]
    pub fn next(self) -> Self {
        match self {
            Self::Host => Self::Username,
            Self::Username => Self::Password,
            Self::Password => Self::Remember,
            Self::Remember => Self::Host,
        }
    }

    /// The previous field, wrapping around.
    #[must_use]
    pub fn previous(self) -> Self {
        match self {
            Self::Host => Self::Remember,
            Self::Username => Self::Host,
            Self::Password => Self::Username,
            Self::Remember => Self::Password,
        }
    }
}

fn normalise_host(typed: &str) -> Result<String, SignInError> {
    let mut host = typed.trim();
    for scheme in ["postgresql://", "postgres://"] {
        if host
            .get(..scheme.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
        {
            host = &host[scheme.len()..];
            break;
        }
    }
    let host = host.strip_suffix('/').unwrap_or(host);
    if host.is_empty() {
        return Err(SignInError::MissingHost);
    }
    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_');
    if host.chars().all(allowed) {
        Ok(host.to_owned())
    } else {
        Err(SignInError::InvalidHost)
    }
}

/// Percent-encodes everything except RFC 3986 unreserved characters.
fn percent_encode(text: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(host: &str, username: &str, password: &str) -> SignInForm {
        SignInForm {
            host: host.into(),
            username: username.into(),
            password: password.into(),
            remember: false,
        }
    }

    mod connection_string {
        use super::*;

        #[test]
        fn uses_port_5432_and_transactions_database() {
            let creds = form("localhost", "postgres", "postgres").submit().unwrap();
            assert_eq!(
                creds.connection_string(),
                "postgres://postgres:postgres@localhost:5432/transactions"
            );
        }

        #[test]
        fn percent_encodes_username_and_password() {
            let creds = form("db.example.com", "me@home", "p@ss:w/rd #1")
                .submit()
                .unwrap();
            assert_eq!(
                creds.connection_string(),
                "postgres://me%40home:p%40ss%3Aw%2Frd%20%231@db.example.com:5432/transactions"
            );
        }

        #[test]
        fn leaves_out_an_empty_password() {
            let creds = form("localhost", "postgres", "").submit().unwrap();
            assert_eq!(
                creds.connection_string(),
                "postgres://postgres@localhost:5432/transactions"
            );
        }

        #[test]
        fn encodes_non_ascii_as_utf8_bytes() {
            assert_eq!(percent_encode("é"), "%C3%A9");
        }
    }

    mod submit {
        use super::*;

        #[test]
        fn trims_host_and_username_but_not_password() {
            let creds = form("  localhost ", " me ", " secret ").submit().unwrap();
            assert_eq!(
                (
                    creds.host.as_str(),
                    creds.username.as_str(),
                    creds.password.as_str()
                ),
                ("localhost", "me", " secret ")
            );
        }

        #[test]
        fn strips_a_pasted_scheme_and_trailing_slash() {
            let creds = form("PostgreSQL://db.local/", "me", "").submit().unwrap();
            assert_eq!(creds.host, "db.local");
        }

        #[test]
        fn accepts_an_ip_address() {
            assert_eq!(
                form("192.168.1.20", "me", "").submit().unwrap().host,
                "192.168.1.20"
            );
        }

        #[test]
        fn blank_host_is_missing() {
            assert_eq!(form("  ", "me", "").submit(), Err(SignInError::MissingHost));
        }

        #[test]
        fn scheme_alone_is_missing() {
            assert_eq!(
                form("postgres://", "me", "").submit(),
                Err(SignInError::MissingHost)
            );
        }

        #[test]
        fn host_with_port_is_invalid() {
            assert_eq!(
                form("localhost:5433", "me", "").submit(),
                Err(SignInError::InvalidHost)
            );
        }

        #[test]
        fn host_with_login_or_path_is_invalid() {
            for host in ["me@localhost", "localhost/transactions", "local host"] {
                assert_eq!(
                    form(host, "me", "").submit(),
                    Err(SignInError::InvalidHost),
                    "{host}"
                );
            }
        }

        #[test]
        fn blank_username_is_missing() {
            assert_eq!(
                form("localhost", " ", "").submit(),
                Err(SignInError::MissingUsername)
            );
        }

        #[test]
        fn errors_name_their_field() {
            assert_eq!(SignInError::MissingUsername.field(), SignInField::Username);
        }
    }

    mod remember {
        use super::*;

        #[test]
        fn new_fills_remembered_values_and_ticks_remember() {
            let form = SignInForm::new(Some(Remembered {
                host: "db".into(),
                username: "me".into(),
            }));
            assert_eq!(
                (form.host.as_str(), form.username.as_str(), form.remember),
                ("db", "me", true)
            );
        }

        #[test]
        fn new_without_remembered_is_blank_and_unticked() {
            assert_eq!(SignInForm::new(None), SignInForm::default());
        }

        #[test]
        fn ticked_remembers_host_and_username() {
            let mut form = form(" db ", " me ", "pw");
            form.remember = true;
            let creds = form.submit().unwrap();
            assert_eq!(
                form.to_remember(&creds),
                Some(Remembered {
                    host: "db".into(),
                    username: "me".into()
                })
            );
        }

        #[test]
        fn unticked_forgets() {
            let form = form("db", "me", "pw");
            let creds = form.submit().unwrap();
            assert_eq!(form.to_remember(&creds), None);
        }
    }

    mod focus {
        use super::*;

        #[test]
        fn starts_on_password_when_remembered() {
            let form = SignInForm::new(Some(Remembered {
                host: "db".into(),
                username: "me".into(),
            }));
            assert_eq!(form.first_empty_field(), SignInFocus::Password);
        }

        #[test]
        fn starts_on_host_when_blank() {
            assert_eq!(SignInForm::default().first_empty_field(), SignInFocus::Host);
        }

        #[test]
        fn next_and_previous_wrap() {
            assert_eq!(
                (SignInFocus::Remember.next(), SignInFocus::Host.previous()),
                (SignInFocus::Host, SignInFocus::Remember)
            );
        }
    }

    #[test]
    fn debug_hides_the_password() {
        let text = format!(
            "{:?} {:?}",
            form("db", "me", "hunter2"),
            form("db", "me", "hunter2").submit().unwrap()
        );
        assert!(!text.contains("hunter2"), "{text}");
    }
}
