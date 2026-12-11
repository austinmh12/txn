//! The sign-in page shared by every interface, and the password rules.
//!
//! The terminal and desktop apps ask for the server's address
//! ([`ServerUrl`]), a username and a password. The web app runs on the
//! server it talks to, so it skips the address and only uses
//! [`SignInForm::credentials`]. The address and username can be remembered
//! between launches ([`Remembered`]); the password never is.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// Shortest password allowed, in characters.
pub const MIN_PASSWORD_LENGTH: usize = 8;

/// A username and password: the body of `POST /api/session`.
///
/// `Debug` hides the password.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Credentials {
    /// Username, trimmed.
    pub username: String,
    /// Password, exactly as typed.
    pub password: String,
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credentials")
            .field("username", &self.username)
            .field("password", &"***")
            .finish()
    }
}

/// A checked server base URL such as `https://budget.example.com` or
/// `http://localhost:3000`, with no trailing `/`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ServerUrl(String);

impl ServerUrl {
    /// Reads a typed address.
    ///
    /// The text is trimmed and a trailing `/` dropped. An `http://` or
    /// `https://` scheme (any case) is kept. Without one, `localhost` and
    /// loopback or private-network IP addresses (`127.0.0.1`, `192.168.x.x`,
    /// `10.x.x.x`, `172.16–31.x.x`, link-local, `[::1]`, `[fd…]`, `[fe80…]`)
    /// get `http://`, because a bare IP on a home network rarely has a TLS
    /// certificate; host names and public addresses get `https://`.
    /// A host name or IP address may be followed by `:port`.
    ///
    /// # Errors
    ///
    /// [`SignInError::MissingServer`] for a blank address, or
    /// [`SignInError::InvalidServer`] for another scheme, a login, path,
    /// query, fragment, bad port or spaces.
    pub fn parse(typed: &str) -> Result<Self, SignInError> {
        let (scheme, authority) = split_scheme(typed.trim())?;
        let authority = authority.strip_suffix('/').unwrap_or(authority);
        if authority.is_empty() {
            return Err(SignInError::MissingServer);
        }
        let (host, port) = split_port(authority)?;
        let host = host.to_ascii_lowercase();
        let scheme = scheme.unwrap_or(if is_local(&host) { "http" } else { "https" });
        Ok(Self(match port {
            Some(port) => format!("{scheme}://{host}:{port}"),
            None => format!("{scheme}://{host}"),
        }))
    }

    /// The base URL, e.g. `https://budget.example.com`.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The full URL of `path` (which starts with `/`) on this server.
    #[must_use]
    pub fn join(&self, path: &str) -> String {
        format!("{}{path}", self.0)
    }
}

impl fmt::Display for ServerUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for ServerUrl {
    type Err = SignInError;

    fn from_str(typed: &str) -> Result<Self, Self::Err> {
        Self::parse(typed)
    }
}

/// Splits off an `http://` or `https://` scheme (lower-cased).
fn split_scheme(text: &str) -> Result<(Option<&'static str>, &str), SignInError> {
    for scheme in ["http", "https"] {
        let prefix_len = scheme.len() + 3;
        if text
            .get(..prefix_len)
            .is_some_and(|start| start.eq_ignore_ascii_case(&format!("{scheme}://")))
        {
            return Ok((Some(scheme), &text[prefix_len..]));
        }
    }
    if text.contains("://") {
        return Err(SignInError::InvalidServer);
    }
    Ok((None, text))
}

/// Splits `host[:port]`, checking both. IPv6 addresses need brackets.
fn split_port(authority: &str) -> Result<(&str, Option<u16>), SignInError> {
    let (host, port) = if authority.starts_with('[') {
        let end = authority.find(']').ok_or(SignInError::InvalidServer)?;
        let (host, rest) = authority.split_at(end + 1);
        let ipv6 = &host[1..host.len() - 1];
        if ipv6.is_empty() || !ipv6.chars().all(|c| c.is_ascii_hexdigit() || c == ':') {
            return Err(SignInError::InvalidServer);
        }
        match rest {
            "" => (host, None),
            _ => (
                host,
                Some(rest.strip_prefix(':').ok_or(SignInError::InvalidServer)?),
            ),
        }
    } else {
        let (host, port) = match authority.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        };
        let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_');
        if host.is_empty() || !host.chars().all(allowed) {
            return Err(SignInError::InvalidServer);
        }
        (host, port)
    };
    let port = port
        .map(|port| {
            Some(port)
                .filter(|port| !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|port| port.parse::<u16>().ok())
                .filter(|&port| port != 0)
                .ok_or(SignInError::InvalidServer)
        })
        .transpose()?;
    Ok((host, port))
}

/// `localhost`, or a loopback, private or link-local IP address.
fn is_local(host: &str) -> bool {
    use std::net::{Ipv4Addr, Ipv6Addr};

    if host == "localhost" {
        return true;
    }
    if let Ok(ip) = host.parse::<Ipv4Addr>() {
        return ip.is_loopback() || ip.is_private() || ip.is_link_local();
    }
    let bracketed = host.strip_prefix('[').and_then(|h| h.strip_suffix(']'));
    bracketed
        .and_then(|h| h.parse::<Ipv6Addr>().ok())
        .is_some_and(|ip| {
            let first = ip.segments()[0];
            // Unique local fc00::/7 and link-local fe80::/10.
            ip.is_loopback() || first & 0xfe00 == 0xfc00 || first & 0xffc0 == 0xfe80
        })
}

/// Server address and username kept between launches when "Remember me" is
/// ticked. The web app leaves `server` empty.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Remembered {
    /// Server address (normalised when it was valid).
    #[serde(default, alias = "host")]
    pub server: String,
    /// Username.
    #[serde(default)]
    pub username: String,
}

/// Which sign-in field a [`SignInError`] is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignInField {
    /// The server address.
    Server,
    /// The username.
    Username,
    /// The password.
    Password,
}

/// Why the sign-in form can't be submitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SignInError {
    /// No server address.
    #[error("Enter the server's address")]
    MissingServer,
    /// The address isn't a plain `http(s)://host[:port]`.
    #[error("Enter the server's address, e.g. https://budget.example.com or localhost:3000")]
    InvalidServer,
    /// No username.
    #[error("Enter a username")]
    MissingUsername,
    /// No password.
    #[error("Enter a password")]
    MissingPassword,
}

impl SignInError {
    /// The field to highlight.
    #[must_use]
    pub fn field(self) -> SignInField {
        match self {
            Self::MissingServer | Self::InvalidServer => SignInField::Server,
            Self::MissingUsername => SignInField::Username,
            Self::MissingPassword => SignInField::Password,
        }
    }
}

/// Editable state of the sign-in page.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct SignInForm {
    /// Server address as typed (unused on the web).
    pub server: String,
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
            .field("server", &self.server)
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
            Some(Remembered { server, username }) => Self {
                server,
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
        if self.server.trim().is_empty() {
            SignInFocus::Server
        } else if self.username.trim().is_empty() {
            SignInFocus::Username
        } else {
            SignInFocus::Password
        }
    }

    /// The checked username and password. The username is trimmed; the
    /// password is used exactly as typed.
    ///
    /// # Errors
    ///
    /// [`SignInError::MissingUsername`] or [`SignInError::MissingPassword`].
    pub fn credentials(&self) -> Result<Credentials, SignInError> {
        let username = self.username.trim();
        if username.is_empty() {
            return Err(SignInError::MissingUsername);
        }
        if self.password.is_empty() {
            return Err(SignInError::MissingPassword);
        }
        Ok(Credentials {
            username: username.to_owned(),
            password: self.password.clone(),
        })
    }

    /// The checked server address (terminal and desktop only).
    ///
    /// # Errors
    ///
    /// As [`ServerUrl::parse`].
    pub fn server_url(&self) -> Result<ServerUrl, SignInError> {
        ServerUrl::parse(&self.server)
    }

    /// What to store after a successful sign-in: the address (normalised
    /// when valid) and the trimmed username when "Remember me" is ticked,
    /// `None` (forget anything stored) when it isn't.
    #[must_use]
    pub fn to_remember(&self) -> Option<Remembered> {
        self.remember.then(|| Remembered {
            server: self
                .server_url()
                .map_or_else(|_| self.server.trim().to_owned(), |url| url.0),
            username: self.username.trim().to_owned(),
        })
    }
}

/// Fields of the sign-in page in tab order. The web app skips
/// [`SignInFocus::Server`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignInFocus {
    /// Server address.
    Server,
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
            Self::Server => Self::Username,
            Self::Username => Self::Password,
            Self::Password => Self::Remember,
            Self::Remember => Self::Server,
        }
    }

    /// The previous field, wrapping around.
    #[must_use]
    pub fn previous(self) -> Self {
        match self {
            Self::Server => Self::Remember,
            Self::Username => Self::Server,
            Self::Password => Self::Username,
            Self::Remember => Self::Password,
        }
    }
}

/// Why a new password was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PasswordError {
    /// Fewer than [`MIN_PASSWORD_LENGTH`] characters.
    #[error("Passwords must be at least {MIN_PASSWORD_LENGTH} characters")]
    TooShort,
    /// The confirmation differs from the new password.
    #[error("The new password and its confirmation don't match")]
    Mismatch,
}

/// Checks a new password and its confirmation (Settings → Change password,
/// and `txn-admin`).
///
/// # Errors
///
/// [`PasswordError::TooShort`] below [`MIN_PASSWORD_LENGTH`] characters,
/// otherwise [`PasswordError::Mismatch`] when `confirm` differs.
pub fn validate_new_password(new: &str, confirm: &str) -> Result<(), PasswordError> {
    if new.chars().count() < MIN_PASSWORD_LENGTH {
        return Err(PasswordError::TooShort);
    }
    if new != confirm {
        return Err(PasswordError::Mismatch);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(server: &str, username: &str, password: &str) -> SignInForm {
        SignInForm {
            server: server.into(),
            username: username.into(),
            password: password.into(),
            remember: false,
        }
    }

    fn url(typed: &str) -> Result<String, SignInError> {
        ServerUrl::parse(typed).map(|url| url.as_str().to_owned())
    }

    mod server_url {
        use super::*;

        #[test]
        fn keeps_an_https_url() {
            assert_eq!(
                url("https://budget.example.com"),
                Ok("https://budget.example.com".into())
            );
        }

        #[test]
        fn trims_and_drops_a_trailing_slash() {
            assert_eq!(
                url("  https://budget.example.com/ "),
                Ok("https://budget.example.com".into())
            );
        }

        #[test]
        fn reads_the_scheme_in_any_case() {
            assert_eq!(url("HTTP://Host:8080"), Ok("http://host:8080".into()));
        }

        #[test]
        fn defaults_to_https_for_a_remote_host() {
            assert_eq!(
                url("budget.example.com"),
                Ok("https://budget.example.com".into())
            );
        }

        #[test]
        fn defaults_to_http_for_localhost() {
            assert_eq!(url("localhost:3000"), Ok("http://localhost:3000".into()));
        }

        #[test]
        fn defaults_to_http_for_loopback_addresses() {
            assert_eq!(
                (url("127.0.0.1:3000"), url("[::1]:3000")),
                (
                    Ok("http://127.0.0.1:3000".into()),
                    Ok("http://[::1]:3000".into())
                )
            );
        }

        #[test]
        fn defaults_to_http_for_private_network_addresses() {
            assert_eq!(
                [
                    url("192.168.1.78:3000"),
                    url("10.0.0.5"),
                    url("172.16.0.1"),
                    url("172.31.255.1"),
                    url("169.254.1.1"),
                    url("[fd00::1]:3000"),
                    url("[fe80::1]"),
                ],
                [
                    Ok("http://192.168.1.78:3000".into()),
                    Ok("http://10.0.0.5".into()),
                    Ok("http://172.16.0.1".into()),
                    Ok("http://172.31.255.1".into()),
                    Ok("http://169.254.1.1".into()),
                    Ok("http://[fd00::1]:3000".into()),
                    Ok("http://[fe80::1]".into()),
                ]
            );
        }

        #[test]
        fn defaults_to_https_for_public_addresses_and_names() {
            assert_eq!(
                [
                    url("8.8.8.8"),
                    url("172.32.0.1"),
                    url("[2001:db8::1]"),
                    url("budget.example.com"),
                ],
                [
                    Ok("https://8.8.8.8".into()),
                    Ok("https://172.32.0.1".into()),
                    Ok("https://[2001:db8::1]".into()),
                    Ok("https://budget.example.com".into()),
                ]
            );
        }

        #[test]
        fn keeps_an_explicit_https_for_a_private_address() {
            assert_eq!(
                url("https://192.168.1.78"),
                Ok("https://192.168.1.78".into())
            );
        }

        #[test]
        fn display_matches_as_str() {
            let server = ServerUrl::parse("localhost:3000").unwrap();
            assert_eq!(server.to_string(), server.as_str());
        }

        #[test]
        fn join_appends_a_path() {
            let server = ServerUrl::parse("localhost:3000/").unwrap();
            assert_eq!(
                server.join("/api/session"),
                "http://localhost:3000/api/session"
            );
        }

        #[test]
        fn blank_is_missing() {
            assert_eq!(url("  "), Err(SignInError::MissingServer));
        }

        #[test]
        fn scheme_alone_is_missing() {
            assert_eq!(url("https://"), Err(SignInError::MissingServer));
        }

        #[test]
        fn refuses_userinfo_paths_queries_fragments_and_spaces() {
            for typed in [
                "me@localhost",
                "https://me:pw@host",
                "localhost/api",
                "host?x=1",
                "host#top",
                "local host",
            ] {
                assert_eq!(url(typed), Err(SignInError::InvalidServer), "{typed}");
            }
        }

        #[test]
        fn refuses_other_schemes() {
            assert_eq!(url("postgres://localhost"), Err(SignInError::InvalidServer));
        }

        #[test]
        fn refuses_bad_ports() {
            for typed in [
                "localhost:",
                "localhost:0",
                "localhost:99999",
                "host:abc",
                "a:1:2",
                "host:+80",
            ] {
                assert_eq!(url(typed), Err(SignInError::InvalidServer), "{typed}");
            }
        }

        #[test]
        fn form_reads_its_server() {
            assert_eq!(
                form(" localhost:3000 ", "me", "pw").server_url(),
                ServerUrl::parse("http://localhost:3000")
            );
        }
    }

    mod credentials {
        use super::*;

        #[test]
        fn trims_username_but_not_password() {
            let creds = form("", " me ", " secret ").credentials().unwrap();
            assert_eq!(
                (creds.username.as_str(), creds.password.as_str()),
                ("me", " secret ")
            );
        }

        #[test]
        fn ignores_the_server() {
            assert!(form("", "me", "pw").credentials().is_ok());
        }

        #[test]
        fn blank_username_is_missing() {
            assert_eq!(
                form("localhost", " ", "pw").credentials(),
                Err(SignInError::MissingUsername)
            );
        }

        #[test]
        fn empty_password_is_missing() {
            assert_eq!(
                form("localhost", "me", "").credentials(),
                Err(SignInError::MissingPassword)
            );
        }

        #[test]
        fn serializes_username_and_password() {
            let json = serde_json::to_string(&form("", "me", "pw").credentials().unwrap()).unwrap();
            assert_eq!(json, r#"{"username":"me","password":"pw"}"#);
        }
    }

    mod errors {
        use super::*;

        #[test]
        fn server_errors_name_the_server() {
            assert_eq!(SignInError::InvalidServer.field(), SignInField::Server);
        }

        #[test]
        fn username_error_names_the_username() {
            assert_eq!(SignInError::MissingUsername.field(), SignInField::Username);
        }

        #[test]
        fn password_error_names_the_password() {
            assert_eq!(SignInError::MissingPassword.field(), SignInField::Password);
        }
    }

    mod remember {
        use super::*;

        #[test]
        fn new_fills_remembered_values_and_ticks_remember() {
            let form = SignInForm::new(Some(Remembered {
                server: "https://db".into(),
                username: "me".into(),
            }));
            assert_eq!(
                (form.server.as_str(), form.username.as_str(), form.remember),
                ("https://db", "me", true)
            );
        }

        #[test]
        fn new_without_remembered_is_blank_and_unticked() {
            assert_eq!(SignInForm::new(None), SignInForm::default());
        }

        #[test]
        fn ticked_remembers_normalised_server_and_trimmed_username() {
            let mut form = form(" localhost:3000/ ", " me ", "pw");
            form.remember = true;
            assert_eq!(
                form.to_remember(),
                Some(Remembered {
                    server: "http://localhost:3000".into(),
                    username: "me".into()
                })
            );
        }

        #[test]
        fn ticked_without_a_server_remembers_the_username() {
            let mut form = form("", "me", "pw");
            form.remember = true;
            assert_eq!(
                form.to_remember(),
                Some(Remembered {
                    server: String::new(),
                    username: "me".into()
                })
            );
        }

        #[test]
        fn unticked_forgets() {
            assert_eq!(form("db", "me", "pw").to_remember(), None);
        }

        #[test]
        fn reads_the_old_host_field() {
            let remembered: Remembered =
                serde_json::from_str(r#"{"host":"db","username":"me"}"#).unwrap();
            assert_eq!(remembered.server, "db");
        }
    }

    mod focus {
        use super::*;

        #[test]
        fn starts_on_password_when_remembered() {
            let form = SignInForm::new(Some(Remembered {
                server: "db".into(),
                username: "me".into(),
            }));
            assert_eq!(form.first_empty_field(), SignInFocus::Password);
        }

        #[test]
        fn starts_on_server_when_blank() {
            assert_eq!(
                SignInForm::default().first_empty_field(),
                SignInFocus::Server
            );
        }

        #[test]
        fn starts_on_username_when_only_the_server_is_filled() {
            assert_eq!(
                form("db", "", "").first_empty_field(),
                SignInFocus::Username
            );
        }

        #[test]
        fn next_and_previous_wrap() {
            assert_eq!(
                (SignInFocus::Remember.next(), SignInFocus::Server.previous()),
                (SignInFocus::Server, SignInFocus::Remember)
            );
        }
    }

    mod new_password {
        use super::*;

        #[test]
        fn accepts_eight_matching_characters() {
            assert_eq!(validate_new_password("abcdefgh", "abcdefgh"), Ok(()));
        }

        #[test]
        fn refuses_seven_characters() {
            assert_eq!(
                validate_new_password("abcdefg", "abcdefg"),
                Err(PasswordError::TooShort)
            );
        }

        #[test]
        fn counts_characters_not_bytes() {
            assert_eq!(
                validate_new_password("ééééééé", "ééééééé"),
                Err(PasswordError::TooShort)
            );
        }

        #[test]
        fn refuses_a_different_confirmation() {
            assert_eq!(
                validate_new_password("abcdefgh", "abcdefgH"),
                Err(PasswordError::Mismatch)
            );
        }

        #[test]
        fn too_short_names_the_minimum() {
            assert_eq!(
                PasswordError::TooShort.to_string(),
                "Passwords must be at least 8 characters"
            );
        }
    }

    #[test]
    fn debug_hides_the_password() {
        let text = format!(
            "{:?} {:?}",
            form("db", "me", "hunter2"),
            form("db", "me", "hunter2").credentials().unwrap()
        );
        assert!(!text.contains("hunter2"), "{text}");
    }
}
