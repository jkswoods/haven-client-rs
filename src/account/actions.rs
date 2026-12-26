use super::*;
use crate::protocol::{
    self,
    api::{self, Change},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    AuthStatus,
    RecoveryStatus,
    Setup,
    Enable,
    Disable,
    ReplaceBackup,
    ReplaceRecovery,
    Revoke,
    Password,
}
impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Self::AuthStatus => "Authenticator",
            Self::RecoveryStatus => "Account recovery",
            Self::Setup => "Set up authenticator",
            Self::Enable => "Enable two-factor authentication",
            Self::Disable => "Disable two-factor authentication",
            Self::ReplaceBackup => "Replace backup codes",
            Self::ReplaceRecovery => "Generate recovery codes",
            Self::Revoke => "Sign out other sessions",
            Self::Password => "Change password",
        }
    }
    pub fn rotates(self) -> bool {
        matches!(self, Self::Revoke | Self::Password | Self::Enable)
    }
    fn path(self) -> &'static str {
        match self {
            Self::AuthStatus => "/api/auth/totp/status",
            Self::RecoveryStatus => "/api/auth/recovery-codes/status",
            Self::Setup => "/api/auth/totp/setup",
            Self::Enable => "/api/auth/totp/verify-setup",
            Self::Disable => "/api/auth/totp/disable",
            Self::ReplaceBackup => "/api/auth/totp/regenerate-backup",
            Self::ReplaceRecovery => "/api/auth/recovery-codes/generate",
            Self::Revoke => "/api/auth/revoke-sessions",
            Self::Password => "/api/auth/change-password",
        }
    }
    pub fn run(self, host: &str, token: &str, form: Fields) -> Result<Reply, String> {
        let value = if matches!(self, Self::AuthStatus | Self::RecoveryStatus) {
            protocol::get_json(host, self.path(), Some(token))?
        } else {
            let body = match self {
                Self::Setup => json!({}),
                Self::Enable => json!({"password":*form.password,"code":form.new.trim()}),
                Self::Password => json!({"currentPassword":*form.password,"newPassword":*form.new}),
                _ => json!({"password":*form.password}),
            };
            api::change(host, token, self.path(), Change::Post(body))?
        };
        self.parse(value)
    }
    fn parse(self, mut v: Value) -> Result<Reply, String> {
        let bad =
            || "Couldn’t verify the response. Check your account before trying again.".to_string();
        if !v.is_object() {
            return Err(bad());
        }
        let token = if self.rotates() {
            match v["token"].take() {
                Value::String(t)
                    if !t.is_empty()
                        && t.len() <= 4096
                        && t.bytes().all(|b| b.is_ascii_graphic()) =>
                {
                    Some(Secret::new(t))
                }
                _ => return Err(bad()),
            }
        } else {
            None
        };
        let view = match self {
            Self::AuthStatus => View::Authenticator(
                v["enabled"].as_bool().ok_or_else(bad)?,
                v["backupCodesRemaining"].as_u64().unwrap_or(0),
            ),
            Self::RecoveryStatus => View::Recovery(v["count"].as_u64().ok_or_else(bad)?),
            Self::Setup => {
                let Value::String(secret) = v["base32Secret"].take() else {
                    return Err(bad());
                };
                if !(16..=128).contains(&secret.len())
                    || !secret
                        .bytes()
                        .all(|b| b.is_ascii_uppercase() || matches!(b, b'2'..=b'7' | b'='))
                {
                    return Err(bad());
                }
                View::Pair(Secret::new(secret))
            }
            Self::Enable | Self::ReplaceBackup | Self::ReplaceRecovery => {
                let recovery = self == Self::ReplaceRecovery;
                if !recovery && v["success"] != true {
                    return Err(bad());
                }
                let source = if recovery { "codes" } else { "backupCodes" };
                let Value::Array(list) = v[source].take() else {
                    return Err(bad());
                };
                if !(1..=32).contains(&list.len()) {
                    return Err(bad());
                }
                let mut codes = Vec::new();
                for code in list {
                    let Value::String(value) = code else {
                        return Err(bad());
                    };
                    if !(6..=64).contains(&value.len())
                        || !value
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                    {
                        return Err(bad());
                    }
                    codes.push(Secret::new(value));
                }
                View::Codes { recovery, codes }
            }
            Self::Disable if v["success"] == true => {
                View::Done("Two-factor authentication is off.")
            }
            Self::Revoke => View::Done("Other sessions were signed out. Reconnecting this device…"),
            Self::Password => View::Done("Password updated. Reconnecting this device…"),
            _ => return Err(bad()),
        };
        Ok(Reply { token, view })
    }
}
pub(super) struct Reply {
    pub view: View,
    pub token: Option<Secret>,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn two_factor_setup_needs_a_fresh_token_and_valid_codes() {
        for response in [
            json!({}),
            json!({"success":true,"backupCodes":["1234-ABCD"]}),
            json!({"success":true,"token":"bogus spaces","backupCodes":[]}),
            json!({"success":true,"token":"example","backupCodes":["bad\nline"]}),
        ] {
            assert!(Action::Enable.parse(response).is_err());
        }
        let ok = Action::Enable
            .parse(json!({"success":true,"token":"rotated","backupCodes":["1234-ABCD"]}))
            .unwrap();
        assert!(matches!(
            ok.view,
            View::Codes {
                recovery: false,
                ..
            }
        ));
        assert!(Action::Revoke.parse(json!({"message":"done"})).is_err());
    }
}
