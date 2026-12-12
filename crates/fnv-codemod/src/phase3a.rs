// SPDX-License-Identifier: MIT OR Apache-2.0
//! Local events for Code Mod API 0.3.

/// Event kinds for API 0.3 `events-v03`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EventKindV03 {
    PortalTraversed,
    InteropTopic,
}

impl EventKindV03 {
    pub const ALL: [Self; 2] = [Self::PortalTraversed, Self::InteropTopic];

    pub const fn name(self) -> &'static str {
        match self {
            Self::PortalTraversed => "portal-traversed",
            Self::InteropTopic => "interop-topic",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name() == name)
    }

    pub const fn bit(self) -> u32 {
        match self {
            Self::PortalTraversed => 1 << 5,
            Self::InteropTopic => 1 << 6,
        }
    }
}

/// Event payloads delivered to API 0.3 mods via `on-event-v03`.
#[derive(Clone, Debug, PartialEq)]
pub enum EventV03 {
    PortalTraversed {
        target_mod_id: Option<String>,
        portal_handle: u64,
        actor: u32,
        dst_cell: Option<String>,
    },
    InteropTopic {
        subscriber_mod_id: String,
        publisher_mod_id: String,
        topic: String,
        payload: Vec<u8>,
    },
}

impl EventV03 {
    pub const fn kind(&self) -> EventKindV03 {
        match self {
            Self::PortalTraversed { .. } => EventKindV03::PortalTraversed,
            Self::InteropTopic { .. } => EventKindV03::InteropTopic,
        }
    }

    pub fn target_mod_id(&self) -> Option<&str> {
        match self {
            Self::InteropTopic {
                subscriber_mod_id, ..
            } => Some(subscriber_mod_id.as_str()),
            Self::PortalTraversed { target_mod_id, .. } => target_mod_id.as_deref(),
        }
    }
}
