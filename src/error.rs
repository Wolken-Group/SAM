//! Fehlertyp der API (`Stop-Api` in Common.ps1) mit Abbildung der PostgreSQL-SQLSTATEs (Http.ps1).

use std::fmt;

#[derive(Debug)]
pub enum ApiError {
    /// `Stop-Api <status> <text> [<code>]`
    Api { status: u16, message: String, code: String },
    /// Fehler der Datenbank (PostgresException bzw. Verbindungsfehler)
    Pg(tokio_postgres::Error),
    /// Alles andere (`throw '...'` in PowerShell) – 500 und Protokolleintrag
    Other(anyhow::Error),
}

pub type ApiResult<T> = Result<T, ApiError>;

impl ApiError {
    pub fn api(status: u16, message: impl Into<String>) -> Self {
        ApiError::Api { status, message: message.into(), code: String::new() }
    }
    pub fn api_code(status: u16, message: impl Into<String>, code: impl Into<String>) -> Self {
        ApiError::Api { status, message: message.into(), code: code.into() }
    }
    pub fn msg(message: impl Into<String>) -> Self {
        ApiError::Other(anyhow::anyhow!(message.into()))
    }

    /// SQLSTATE eines Datenbankfehlers (auch in einer Kette)
    pub fn sqlstate(&self) -> Option<String> {
        match self {
            ApiError::Pg(e) => e.as_db_error().map(|d| d.code().code().to_string()),
            ApiError::Other(e) => {
                for c in e.chain() {
                    if let Some(pg) = c.downcast_ref::<tokio_postgres::Error>() {
                        return pg.as_db_error().map(|d| d.code().code().to_string());
                    }
                }
                None
            }
            _ => None,
        }
    }

    pub fn is_api(&self) -> bool {
        matches!(self, ApiError::Api { .. })
    }

    /// Status, Meldung und Code wie in `Invoke-ApiRequest` (catch-Block). `log` = Protokolleintrag nötig.
    pub fn to_response_parts(&self) -> (u16, String, String, bool) {
        if let ApiError::Api { status, message, code } = self {
            return (*status, message.clone(), code.clone(), false);
        }
        match self.sqlstate().as_deref() {
            Some("23505") => (409, "Ein Datensatz mit diesen Angaben existiert bereits.".into(), String::new(), false),
            Some("23503") => (409, "Der Datensatz wird noch verwendet oder verweist auf etwas Nicht-Vorhandenes.".into(), String::new(), false),
            Some("23514") => (400, "Ungültiger Wert.".into(), String::new(), false),
            Some("23P01") => (409, "Das Medium ist zu dieser Zeit bereits gebucht.".into(), "booked".into(), false),
            _ => (500, "Interner Serverfehler.".into(), String::new(), true),
        }
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ApiError::Api { message, .. } => write!(f, "{message}"),
            ApiError::Pg(e) => match e.as_db_error() {
                // wie Npgsql PostgresException.Message: "23505: Text"
                Some(d) => write!(f, "{}: {}", d.code().code(), d.message()),
                None => write!(f, "{e}"),
            },
            ApiError::Other(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for ApiError {}

impl From<tokio_postgres::Error> for ApiError {
    fn from(e: tokio_postgres::Error) -> Self {
        ApiError::Pg(e)
    }
}
impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self {
        // ApiError in anyhow verpackt? wieder auspacken
        match e.downcast::<ApiError>() {
            Ok(a) => a,
            Err(e) => match e.downcast::<tokio_postgres::Error>() {
                Ok(p) => ApiError::Pg(p),
                Err(e) => ApiError::Other(e),
            },
        }
    }
}
impl From<std::io::Error> for ApiError {
    fn from(e: std::io::Error) -> Self {
        ApiError::Other(e.into())
    }
}
impl From<deadpool_postgres::PoolError> for ApiError {
    fn from(e: deadpool_postgres::PoolError) -> Self {
        match e {
            deadpool_postgres::PoolError::Backend(pg) => ApiError::Pg(pg),
            other => ApiError::Other(anyhow::anyhow!("{other}")),
        }
    }
}
impl From<serde_json::Error> for ApiError {
    fn from(e: serde_json::Error) -> Self {
        ApiError::Other(e.into())
    }
}
impl From<String> for ApiError {
    fn from(s: String) -> Self {
        ApiError::msg(s)
    }
}
impl From<&str> for ApiError {
    fn from(s: &str) -> Self {
        ApiError::msg(s)
    }
}

/// `Stop-Api 400 'Text' ['code']` als frühes `return Err(...)`
#[macro_export]
macro_rules! stop_api {
    ($status:expr, $msg:expr) => { return Err($crate::error::ApiError::api($status, $msg)) };
    ($status:expr, $msg:expr, $code:expr) => { return Err($crate::error::ApiError::api_code($status, $msg, $code)) };
}

/// `throw 'Text'` als frühes `return Err(...)`
#[macro_export]
macro_rules! throw {
    ($($a:tt)*) => { return Err($crate::error::ApiError::msg(format!($($a)*))) };
}

pub fn api(status: u16, message: impl Into<String>) -> ApiError {
    ApiError::api(status, message)
}
pub fn api_code(status: u16, message: impl Into<String>, code: impl Into<String>) -> ApiError {
    ApiError::api_code(status, message, code)
}

impl ApiError {
    /// Fehlerkette für das Protokoll (statt des PowerShell-ScriptStackTrace)
    pub fn stack(&self) -> String {
        match self {
            ApiError::Other(e) => e.chain().skip(1).map(|c| c.to_string()).collect::<Vec<_>>().join(" <- "),
            ApiError::Pg(e) => match e.as_db_error() {
                Some(d) => format!("{}{}", d.detail().map(|x| format!("Detail: {x} ")).unwrap_or_default(), d.where_().map(|x| format!("Where: {x}")).unwrap_or_default()),
                None => String::new(),
            },
            _ => String::new(),
        }
    }
}
