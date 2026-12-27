use serde::Serialize;

/// Protokollversion der API (`GET /api/v1/info`). Die Webseite prüft `minProtocolVersion <= ihre Version <= protocolVersion`.
pub const PROTOCOL_VERSION: u32 = 2;
pub const MIN_PROTOCOL_VERSION: u32 = 2;

/// Fehlercodes der API mit passendem HTTP-Status (Tabelle in `docs/remote-api.md`, Abschnitt 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    Unauthorized,
    Disabled,
    OriginNotAllowed,
    HostNotAllowed,
    RateLimited,
    UnknownCommand,
    LocalOnly,
    Forbidden,
    InvalidArgs,
    NotFound,
    Conflict,
    ServerRunning,
    NoPermission,
    TooLarge,
    UnsupportedType,
    WrongLoader,
    ChecksumMismatch,
    Network,
    Incompatible,
    Internal,
}

impl ErrorCode {
    pub const ALL: [ErrorCode; 20] = [
        ErrorCode::Unauthorized,
        ErrorCode::Disabled,
        ErrorCode::OriginNotAllowed,
        ErrorCode::HostNotAllowed,
        ErrorCode::RateLimited,
        ErrorCode::UnknownCommand,
        ErrorCode::LocalOnly,
        ErrorCode::Forbidden,
        ErrorCode::InvalidArgs,
        ErrorCode::NotFound,
        ErrorCode::Conflict,
        ErrorCode::ServerRunning,
        ErrorCode::NoPermission,
        ErrorCode::TooLarge,
        ErrorCode::UnsupportedType,
        ErrorCode::WrongLoader,
        ErrorCode::ChecksumMismatch,
        ErrorCode::Network,
        ErrorCode::Incompatible,
        ErrorCode::Internal,
    ];

    pub const fn http_status(self) -> u16 {
        match self {
            ErrorCode::Unauthorized => 401,
            ErrorCode::Disabled => 503,
            ErrorCode::OriginNotAllowed | ErrorCode::LocalOnly | ErrorCode::Forbidden | ErrorCode::NoPermission => 403,
            ErrorCode::HostNotAllowed => 421,
            ErrorCode::RateLimited => 429,
            ErrorCode::UnknownCommand | ErrorCode::NotFound => 404,
            ErrorCode::InvalidArgs => 400,
            ErrorCode::Conflict | ErrorCode::ServerRunning => 409,
            ErrorCode::TooLarge => 413,
            ErrorCode::UnsupportedType => 415,
            ErrorCode::WrongLoader | ErrorCode::ChecksumMismatch => 422,
            ErrorCode::Network => 502,
            ErrorCode::Incompatible => 426,
            ErrorCode::Internal => 500,
        }
    }

    pub fn as_str(self) -> String {
        serde_json::to_value(self)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default()
    }
}

/// Jeder Fehler der API als JSON: `{ "ok": false, "error": "…", "code": "forbidden" }`.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ApiError {
    pub ok: bool,
    pub error: String,
    pub code: ErrorCode,
}

impl ApiError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> ApiError {
        ApiError {
            ok: false,
            error: message.into(),
            code,
        }
    }
}

/// Ordnet einer Fehlermeldung (z. B. beim Ablegen eines Uploads) einen Code zu.
pub fn classify(m: &str) -> ErrorCode {
    let m = m.to_lowercase();
    let rules: [(&[&str], ErrorCode); 9] = [
        (&["upload-recht", "berechtigung"], ErrorCode::NoPermission),
        (&["stoppe den server", "stoppe zuerst"], ErrorCode::ServerRunning),
        (&["prüfsumme"], ErrorCode::ChecksumMismatch),
        (&["nicht gefunden", "existiert nicht mehr"], ErrorCode::NotFound),
        (&["existiert bereits"], ErrorCode::Conflict),
        (&["größer als das limit", "zu groß"], ErrorCode::TooLarge),
        (
            &[
                "gebaut, dieser server",
                "modpack ist für",
                "nutzt keinen unterstützten",
                "brauchen einen",
            ],
            ErrorCode::WrongLoader,
        ),
        (
            &[
                "dateityp nicht erlaubt",
                "unbekannte zip",
                "nur zu einem bedrock",
                "unterstützt keine mods",
                "für bedrock nutze",
            ],
            ErrorCode::UnsupportedType,
        ),
        (&["ungültig", "unzulässig", "nicht erlaubt"], ErrorCode::InvalidArgs),
    ];
    let hit = rules.iter().find(|(w, _)| w.iter().any(|x| m.contains(x)));
    hit.map_or(
        if m.contains("verbindung") {
            ErrorCode::Network
        } else {
            ErrorCode::Internal
        },
        |r| r.1,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_codes_match_the_documented_table() {
        let doc = include_str!("../../../docs/remote-api.md");
        for c in ErrorCode::ALL {
            let name = c.as_str();
            let row = doc.lines().find(|l| l.starts_with(&format!("| `{name}` |")));
            let row = row.unwrap_or_else(|| panic!("`{name}` fehlt in docs/remote-api.md"));
            assert!(
                row.contains(&format!("| {} |", c.http_status())),
                "falscher HTTP-Status für {name}: {row}"
            );
        }
    }

    #[test]
    fn error_json_shape() {
        let j = serde_json::to_value(ApiError::new(ErrorCode::Forbidden, "Dafür fehlt die Berechtigung.")).unwrap_or_default();
        assert_eq!(j["ok"], false);
        assert_eq!(j["code"], "forbidden");
        assert_eq!(j["error"], "Dafür fehlt die Berechtigung.");
    }

    #[test]
    fn protocol_version_matches_the_doc() {
        let doc = include_str!("../../../docs/remote-api.md");
        assert!(doc.contains(&format!("`protocolVersion: {PROTOCOL_VERSION}`")));
        const _: () = assert!(MIN_PROTOCOL_VERSION <= PROTOCOL_VERSION);
    }
}
