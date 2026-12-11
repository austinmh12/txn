//! Custom colours chosen on the Settings page.
//!
//! The user's [`Palette`] is part of their settings, kept on the server,
//! and applied as CSS custom properties on `<html>`, overriding the theme
//! defaults in `style.css`. A reset role's properties are removed so the
//! light or dark theme default shows again. A copy is cached in the browser
//! under [`COLORS_STORAGE_KEY`] as JSON (only the roles that were changed,
//! e.g. `{"good":"#b7e1cd"}`) for `index.html`'s pre-paint script.
//!
//! `index.html` repeats [`palette_properties`] in its pre-paint script;
//! keep the two in step.

use txn_core::colors::{ColorRole, Palette, Rgb};

/// Browser storage key caching the [`Palette`] as JSON for the pre-paint
/// script.
pub const COLORS_STORAGE_KEY: &str = "txn-web.colors";

/// Text colour of the light theme, used on light custom colours.
const DARK_TEXT: Rgb = Rgb::from_u32(0x0020_2124);
/// Text colour of the dark theme, used on dark custom colours.
const LIGHT_TEXT: Rgb = Rgb::from_u32(0x00e8_eaed);

/// The palette stored as `json`; the default palette when nothing (or
/// something unreadable) is stored. Only `index.html`'s pre-paint script
/// reads the cached palette, so this exists to test the format it reads.
#[cfg(test)]
pub fn parse_palette(json: Option<&str>) -> Palette {
    json.and_then(|json| serde_json::from_str(json).ok())
        .unwrap_or_default()
}

/// `palette` as stored JSON, listing only the changed roles.
pub fn palette_json(palette: &Palette) -> String {
    // Serialising plain strings cannot fail; "{}" would read back as default.
    serde_json::to_string(palette).unwrap_or_else(|_| "{}".to_owned())
}

/// The `style.css` custom property holding `role`'s colour.
pub const fn css_variable(role: ColorRole) -> &'static str {
    match role {
        ColorRole::Accent => "--accent",
        ColorRole::Good => "--pos",
        ColorRole::Neutral => "--flat",
        ColorRole::Bad => "--neg",
    }
}

/// Custom property holding the text colour used on `role`'s cells.
const fn text_variable(role: ColorRole) -> &'static str {
    match role {
        // The accent's text colour already has a name in style.css.
        ColorRole::Accent => "--on-accent",
        ColorRole::Good => "--pos-text",
        ColorRole::Neutral => "--flat-text",
        ColorRole::Bad => "--neg-text",
    }
}

/// `role`'s colour in `style.css` when nothing is chosen: the dark palette
/// when `dark`, else [`ColorRole::light_default`].
pub const fn theme_default(role: ColorRole, dark: bool) -> Rgb {
    if !dark {
        return role.light_default();
    }
    Rgb::from_u32(match role {
        ColorRole::Accent => 0x008a_b4f8,
        ColorRole::Good => 0x001f_4d37,
        ColorRole::Neutral => 0x005a_4a14,
        ColorRole::Bad => 0x006e_2b2b,
    })
}

/// Value of `role`'s colour picker: the chosen colour, else the default of
/// the active theme.
pub fn picker_value(palette: &Palette, role: ColorRole, dark: bool) -> String {
    palette.resolve(role, theme_default(role, dark)).to_string()
}

/// Readable text on `color`: the light theme's dark text on light colours,
/// the dark theme's light text on dark ones.
pub fn text_on(color: Rgb) -> Rgb {
    if color.is_light() {
        DARK_TEXT
    } else {
        LIGHT_TEXT
    }
}

/// A custom property to set on `<html>`, or to remove when `value` is
/// `None`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyleProperty {
    /// Property name, e.g. `--pos`.
    pub name: &'static str,
    /// Value to set; `None` removes the override.
    pub value: Option<String>,
}

/// The custom properties `role` overrides when set to `color`, or removes
/// when `color` is `None`.
///
/// Every role sets its colour and the text colour used on it. The accent
/// also sets its hover shade, and `--accent-text-light` / `--accent-text-dark`:
/// the colour of accent text (links) on light and dark pages, which falls
/// back to the normal text colour when the accent would not stand out.
pub fn role_properties(role: ColorRole, color: Option<Rgb>) -> Vec<StyleProperty> {
    let property = |name, value: &dyn Fn(Rgb) -> String| StyleProperty {
        name,
        value: color.map(value),
    };
    let mut properties = vec![property(css_variable(role), &|color| color.to_string())];
    if role == ColorRole::Accent {
        properties.push(property("--accent-hover", &|color| {
            format!("color-mix(in srgb, {color} 85%, var(--text))")
        }));
    }
    properties.push(property(text_variable(role), &|color| {
        text_on(color).to_string()
    }));
    if role == ColorRole::Accent {
        properties.push(property("--accent-text-light", &|color| {
            on_page(color, !color.is_light())
        }));
        properties.push(property("--accent-text-dark", &|color| {
            on_page(color, color.is_light())
        }));
    }
    properties
}

/// `color` as text when it `contrasts` with the page, else the page's text.
fn on_page(color: Rgb, contrasts: bool) -> String {
    if contrasts {
        color.to_string()
    } else {
        "var(--text)".to_owned()
    }
}

/// [`role_properties`] of every role in `palette`.
pub fn palette_properties(palette: &Palette) -> Vec<StyleProperty> {
    ColorRole::ALL
        .into_iter()
        .flat_map(|role| role_properties(role, palette.get(role)))
        .collect()
}

#[cfg(test)]
#[path = "tests/colors.rs"]
mod tests;
