//! Alarms: conditions on tags that the runtime watches, whatever screen is shown.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Alarm {
    pub name: String,
    /// What the operator reads.
    pub text: String,
    pub class: Class,
    pub tag: String,
    pub when: When,
    /// For [`When::Above`] and [`When::Below`].
    pub limit: f64,
    /// How far the value must come back from the limit before the alarm is gone.
    pub deadband: f64,
    /// How long the condition must last before the alarm comes.
    pub delay_ms: u32,
}

impl Default for Alarm {
    fn default() -> Self {
        Alarm {
            name: String::new(),
            text: String::new(),
            class: Class::Error,
            tag: String::new(),
            when: When::On,
            limit: 0.0,
            deadband: 0.0,
            delay_ms: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    /// Stays in the list until it is gone and an operator has acknowledged it.
    #[default]
    Error,
    /// Leaves the list by itself.
    Warning,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum When {
    /// A Bool is TRUE.
    #[default]
    On,
    /// A Bool is FALSE.
    Off,
    Above,
    Below,
}

impl When {
    /// Whether it compares with the limit.
    pub fn compares(self) -> bool {
        matches!(self, When::Above | When::Below)
    }
}

impl Alarm {
    /// Whether the condition is met; `on`: whether it was until now.
    pub fn met(&self, value: f64, on: bool) -> bool {
        let back = if on { self.deadband } else { 0.0 };
        match self.when {
            When::On => value != 0.0,
            When::Off => value == 0.0,
            When::Above => value > self.limit - back,
            When::Below => value < self.limit + back,
        }
    }
}
