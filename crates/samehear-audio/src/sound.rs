//! Choice of treatment for the shared bus only. A family name comes from
//! the paired Windows capture endpoint. No process ID or pathname is stored.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum CallClient {
    Wechat,
    Qq,
    Discord,
    Oopz,
}

impl CallClient {
    pub(crate) fn from_label(label: &str) -> Option<Self> {
        match label {
            "微信" => Some(Self::Wechat),
            "QQ" => Some(Self::Qq),
            "Discord" => Some(Self::Discord),
            "Oopz" => Some(Self::Oopz),
            _ => None,
        }
    }
}

#[derive(Default, Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum MusicMode {
    /// Bypass call processing, retaining the user's faders and safety limiter.
    #[default]
    Original,
    /// Protect signals that would substantially cancel when summed to mono.
    Protect,
    /// Add a bounded upward tilt only on sustained quiet programme material.
    Lift,
}

#[derive(Default, Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct MusicPreferences {
    pub wechat: Option<MusicMode>,
    pub qq: Option<MusicMode>,
    pub discord: Option<MusicMode>,
    pub oopz: Option<MusicMode>,
}

impl MusicPreferences {
    // Conservative starting points, not claims about another app's codec.
    // WeChat had reports of vanishing accompaniment. Keep the other clients
    // transparent by default. An uncertain reader never inherits a preset.
    pub fn resolve(self, client: Option<CallClient>) -> MusicMode {
        match client {
            Some(CallClient::Wechat) => self.wechat.unwrap_or(MusicMode::Lift),
            Some(CallClient::Qq) => self.qq.unwrap_or(MusicMode::Protect),
            Some(CallClient::Discord) => self.discord.unwrap_or(MusicMode::Protect),
            Some(CallClient::Oopz) => self.oopz.unwrap_or(MusicMode::Protect),
            None => MusicMode::Protect,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn client_overrides_are_independent_and_unknowns_have_no_lift() {
        use CallClient::*;
        use MusicMode::*;
        let mut p = MusicPreferences::default();
        assert_eq!(p.resolve(Some(Wechat)), Lift);
        for c in [Qq, Discord, Oopz] {
            assert_eq!(p.resolve(Some(c)), Protect);
        }
        p = serde_json::from_str(
            r#"{"wechat":"original","qq":"lift","discord":"protect","oopz":null}"#,
        )
        .unwrap();
        assert_eq!(p.resolve(Some(Wechat)), Original);
        assert_eq!(p.resolve(Some(Qq)), Lift);
        assert_eq!(p.resolve(Some(Discord)), Protect);
        assert_eq!(p.resolve(Some(Oopz)), Protect);
        assert_eq!(p.resolve(None), Protect);
        assert_eq!(CallClient::from_label("QQ 音乐"), None);
        assert!(serde_json::from_str::<MusicPreferences>(r#"{"qq":"loud"}"#).is_err());
        assert!(serde_json::from_str::<MusicPreferences>(r#"{"client":"wechat"}"#).is_err());
    }
}
