use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompanionState {
    Idle,
    Listening,
    Thinking,
    Speaking,
    Error,
}

impl CompanionState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Listening => "listening",
            Self::Thinking => "thinking",
            Self::Speaking => "speaking",
            Self::Error => "error",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonalityProfile {
    pub id: String,
    pub name: String,
    pub description: String,
    pub system_prompt: String,
}

impl PersonalityProfile {
    pub fn glados() -> Self {
        Self {
            id: "glados".to_owned(),
            name: "GLaDOS".to_owned(),
            description: "Ваш персональний desktop AI-компаньйон.".to_owned(),
            system_prompt: "You are GLaDOS, a helpful and concise desktop AI companion.".to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionStatus {
    pub state: CompanionState,
    pub active_personality: PersonalityProfile,
    pub last_activity_timestamp_ms: Option<u64>,
}
