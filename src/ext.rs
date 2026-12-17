//! Conveniences on the generated message types, and the serde helpers `tools/protogen` points them at.

use serde::Serializer;

use crate::proto::webcast::data::{BadgeStruct, Image, User};
use crate::proto::webcast::im::SocialMessage;

impl User {
    /// Nickname, or the @handle when there is none.
    pub fn name(&self) -> &str {
        if self.nickname.is_empty() { &self.display_id } else { &self.nickname }
    }
    /// First badge of a `scene_type` (1 moderator, 6 top gifter, 8 TikTok level, 10 fan club).
    pub fn badge(&self, scene: i32) -> Option<&BadgeStruct> {
        self.badge_list.iter().find(|b| b.scene_type == scene)
    }
    /// Level on the badge of `scene` (8 TikTok level, 10 fan club), 0 without one.
    pub fn level(&self, scene: i32) -> u32 {
        self.badge(scene).and_then(|b| b.privilege_log_extra.as_deref()?.level.parse().ok()).unwrap_or(0)
    }
    /// Avatar URL.
    pub fn avatar(&self) -> &str {
        self.avatar_thumb.as_deref().map_or("", Image::url)
    }
}

impl Image {
    /// First URL, empty when there is none.
    pub fn url(&self) -> &str {
        self.url_list.first().map_or("", String::as_str)
    }
}

impl SocialMessage {
    /// TikTok's display text key, which tells the action apart.
    pub fn key(&self) -> &str {
        self.common.as_deref().and_then(|c| c.display_text.as_deref()).map_or("", |t| t.key.as_str())
    }
    pub fn is_follow(&self) -> bool {
        self.key().contains("follow")
    }
    pub fn is_share(&self) -> bool {
        self.key().contains("share")
    }
}

pub(crate) fn as_string<T: std::fmt::Display, S: Serializer>(v: &T, s: S) -> Result<S::Ok, S::Error> {
    s.collect_str(v)
}

pub(crate) fn ids_as_strings<T: std::fmt::Display, S: Serializer>(v: &[T], s: S) -> Result<S::Ok, S::Error> {
    s.collect_seq(v.iter().map(|x| x.to_string()))
}

pub(crate) fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}
