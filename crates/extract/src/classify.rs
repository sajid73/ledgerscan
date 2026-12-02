//! Turns an HTTP result into the failure classes the engine reacts to.

use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub enum HttpError {
    Status { code: u16, body: String },
    /// Could not connect, connection dropped, DNS failure.
    Network(String),
    Timeout,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Failure {
    /// HTTP 429 and the quota is a daily one.
    DailyLimit,
    /// Any other 429 (per-minute). Not tracked: the engine just moves to the next key.
    OtherLimit,
    InvalidKey,
    ModelNotFound,
    Server(u16),
    Network,
    /// The request itself was refused (not a key problem).
    Rejected(u16, String),
}

/// Reads Google's structured error details first (QuotaFailure violations), text matching only as a fallback.
pub fn is_daily_limit(body: &str) -> bool {
    let has_daily = |s: &str| {
        let l = s.to_lowercase();
        l.contains("perday") || l.contains("per_day") || l.contains("per day") || l.contains("daily")
    };
    if let Ok(v) = serde_json::from_str::<Value>(body) {
        if let Some(details) = v.pointer("/error/details").and_then(|d| d.as_array()) {
            for d in details {
                let ty = d.get("@type").and_then(|t| t.as_str()).unwrap_or("");
                if ty.contains("QuotaFailure") {
                    if let Some(vs) = d.get("violations").and_then(|v| v.as_array()) {
                        for viol in vs {
                            for k in ["quotaId", "quotaMetric"] {
                                if viol.get(k).and_then(|x| x.as_str()).map(has_daily).unwrap_or(false) {
                                    return true;
                                }
                            }
                        }
                        // A structured QuotaFailure without a daily marker is a per-minute style limit.
                        return false;
                    }
                }
            }
        }
    }
    has_daily(body)
}

pub fn classify(e: &HttpError) -> Failure {
    match e {
        HttpError::Network(_) | HttpError::Timeout => Failure::Network,
        HttpError::Status { code, body } => match *code {
            429 => {
                if is_daily_limit(body) {
                    Failure::DailyLimit
                } else {
                    Failure::OtherLimit
                }
            }
            401 | 403 => Failure::InvalidKey,
            400 if body.contains("API_KEY_INVALID") || body.contains("API key not valid") => Failure::InvalidKey,
            404 => Failure::ModelNotFound,
            c if c >= 500 => Failure::Server(c),
            c => Failure::Rejected(c, short(body)),
        },
    }
}

fn short(body: &str) -> String {
    let msg = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| v.pointer("/error/message").and_then(|m| m.as_str()).map(|s| s.to_string()))
        .unwrap_or_else(|| body.to_string());
    msg.chars().take(300).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(code: u16, body: &str) -> HttpError {
        HttpError::Status { code, body: body.to_string() }
    }

    #[test]
    fn daily_vs_minute_limit_from_structured_details() {
        let daily = r#"{"error":{"code":429,"message":"quota","details":[{"@type":"type.googleapis.com/google.rpc.QuotaFailure","violations":[{"quotaMetric":"generativelanguage.googleapis.com/generate_content_free_tier_requests","quotaId":"GenerateRequestsPerDayPerProjectPerModel-FreeTier"}]}]}}"#;
        let minute = r#"{"error":{"code":429,"message":"quota","details":[{"@type":"type.googleapis.com/google.rpc.QuotaFailure","violations":[{"quotaId":"GenerateRequestsPerMinutePerProjectPerModel-FreeTier"}]},{"@type":"type.googleapis.com/google.rpc.RetryInfo","retryDelay":"23s"}]}}"#;
        assert_eq!(classify(&st(429, daily)), Failure::DailyLimit);
        assert_eq!(classify(&st(429, minute)), Failure::OtherLimit);
        // plain text fallback
        assert_eq!(classify(&st(429, "Quota exceeded: requests per day")), Failure::DailyLimit);
        assert_eq!(classify(&st(429, "slow down")), Failure::OtherLimit);
    }

    #[test]
    fn other_classes() {
        assert_eq!(classify(&st(401, "")), Failure::InvalidKey);
        assert_eq!(classify(&st(403, "")), Failure::InvalidKey);
        assert_eq!(classify(&st(400, "API key not valid. Please pass a valid API key.")), Failure::InvalidKey);
        assert_eq!(classify(&st(404, "model not found")), Failure::ModelNotFound);
        assert_eq!(classify(&st(503, "overloaded")), Failure::Server(503));
        assert_eq!(classify(&st(500, "")), Failure::Server(500));
        assert!(matches!(classify(&st(400, r#"{"error":{"message":"bad schema"}}"#)), Failure::Rejected(400, m) if m == "bad schema"));
        assert_eq!(classify(&HttpError::Timeout), Failure::Network);
        assert_eq!(classify(&HttpError::Network("dns".into())), Failure::Network);
    }
}
