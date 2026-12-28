use std::time::Duration;

use prost::Message;
use serde::{Serialize, Serializer};
use serde_json::{Map, Value, json};

use crate::Error;
use crate::proto::webcast::im;

/// The room's host, known once connected.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Host {
    pub nickname: String,
    pub avatar: String,
}

/// Why a session stopped for good.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum StopReason {
    /// The LIVE ended, or a reconnect found the channel no longer live.
    Ended,
    /// Connecting failed or the connection dropped, and the reconnect policy gave up.
    Disconnected,
}

fn millis<S: Serializer>(d: &Duration, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_u64(d.as_millis() as u64)
}

macro_rules! events {
    ($($(#[$doc:meta])* $variant:ident($ty:ident) = $kind:literal,)*) => {
        /// Everything a session emits, in order. Serializes to JSON as `{ "type": "chat", "data": { ... } }`.
        ///
        /// Room messages carry TikTok's own message types (see [`crate::proto`]), one variant per method,
        /// `Webcast` prefix and `Message` suffix dropped.
        #[derive(Debug, Clone, Serialize)]
        #[serde(tag = "type", content = "data", rename_all = "camelCase", rename_all_fields = "camelCase")]
        #[non_exhaustive]
        pub enum Event {
            /// A connection attempt started; `attempt` 0 is the first.
            Connecting { attempt: u32 },
            Connected { room_id: String, host: Host },
            /// A connection attempt failed; `Reconnecting` or `Stopped` follows.
            Failed { attempt: u32, error: Error },
            /// The connection dropped during the LIVE.
            Disconnected,
            Reconnecting {
                attempt: u32,
                #[serde(rename = "delayMs", serialize_with = "millis")]
                delay: Duration,
            },
            /// TikTok said the LIVE ended.
            Ended,
            /// Last event of a session.
            Stopped { reason: StopReason },
            $($(#[$doc])* $variant(Box<im::$ty>),)*
            /// A message type this crate has no schema for: TikTok's method name and its fields by number.
            Unknown { method: String, fields: Value },
        }

        impl Event {
            /// The `type` name used in JSON.
            pub fn kind(&self) -> &'static str {
                match self {
                    Event::Connecting { .. } => "connecting",
                    Event::Connected { .. } => "connected",
                    Event::Failed { .. } => "failed",
                    Event::Disconnected => "disconnected",
                    Event::Reconnecting { .. } => "reconnecting",
                    Event::Ended => "ended",
                    Event::Stopped { .. } => "stopped",
                    $(Event::$variant(_) => $kind,)*
                    Event::Unknown { .. } => "unknown",
                }
            }
        }

        fn typed(method: &str, b: &[u8]) -> Option<Event> {
            let name = method.strip_prefix("Webcast").unwrap_or(method);
            if name == "ControlMessage" {
                let m = im::ControlMessage::decode(b).ok()?;
                return Some(if m.action == 3 { Event::Ended } else { Event::Control(Box::new(m)) });
            }
            // The one method whose type has another name.
            let name = if name == "RoomPinMessage" { "PinMessage" } else { name };
            // prost spells some names differently ("AISummaryMessage" -> AiSummaryMessage).
            $(if name.eq_ignore_ascii_case(stringify!($ty)) {
                return Some(Event::$variant(Box::new(im::$ty::decode(b).ok()?)));
            })*
            None
        }

        #[cfg(test)]
        fn every_room_event() -> Vec<Event> {
            vec![$(Event::$variant(Default::default()),)*]
        }
    };
}

events! {
    /// A feature of the LIVE was suspended for a while: `scene` `GIFT` for `duration` seconds.
    AccessRecall(AccessRecallMessage) = "accessRecall",
    AiSummary(AiSummaryMessage) = "aiSummary",
    /// Animated banner over the chat (high-level viewer joined, fan club level up, ...).
    Barrage(BarrageMessage) = "barrage",
    BattleGameplay(BattleGameplayMessage) = "battleGameplay",
    /// A notice from TikTok about an account, such as a risk warning: see `biz_type` and `punish_info`.
    Bottom(BottomMessage) = "bottom",
    /// Live captions of what is being said, one message per language, TikTok's translations included.
    Caption(CaptionMessage) = "caption",
    /// A small prompt with a button over the chat, such as a reminder to pin something: see `scene` and `desc`.
    Capsule(CapsuleMessage) = "capsule",
    Chat(ChatMessage) = "chat",
    /// The screen layout of a co-host session changed.
    CohostLayoutUpdate(CohostLayoutUpdateMessage) = "cohostLayoutUpdate",
    /// Many viewers posting the same comment, counted; the comments themselves still arrive as [`Event::Chat`].
    CommentTray(CommentTrayMessage) = "commentTray",
    /// A match inside one LIVE, such as between two members of a group LIVE: `type` says which part is filled in (3 `start`,
    /// 6 `score_change`, 5 `settle_end`). PK battles between rooms are [`Event::LinkMicBattle`].
    Competition(CompetitionMessage) = "competition",
    /// Ranking of a competition between the members of a group LIVE.
    CompetitionRankList(CompetitionRankListMessage) = "competitionRankList",
    /// Room control: `action` 1 the host paused, 2 is back, 4 TikTok ended the LIVE (`perception_dialog` and
    /// `punish_info` say why; [`Event::Ended`] follows). The normal end is [`Event::Ended`] alone.
    Control(ControlMessage) = "control",
    EmoteChat(EmoteChatMessage) = "emoteChat",
    Envelope(EnvelopeMessage) = "envelope",
    FansEvent(FansEventMessage) = "fansEvent",
    Fansclub(FansclubMessage) = "fansclub",
    GameHighlightHypeRounds(GameHighlightHypeRoundsMessage) = "gameHighlightHypeRounds",
    GameHighlightHypeSticker(GameHighlightHypeStickerMessage) = "gameHighlightHypeSticker",
    GameMoment(GameMomentMessage) = "gameMoment",
    GameServerFeature(GameServerFeatureMessage) = "gameServerFeature",
    GiftDynamicRestriction(GiftDynamicRestrictionMessage) = "giftDynamicRestriction",
    /// One step of a gift streak: TikTok sends a message per tap while the sender keeps tapping, then a last one
    /// with `repeat_end`. `repeat_count` is the streak total so far; `fan_ticket_count` the coins this message adds.
    Gift(GiftMessage) = "gift",
    /// Progress of a gift whose variants the host collects, such as the destinations of "Travel with You".
    GiftCollectionUpdate(GiftCollectionUpdateMessage) = "giftCollectionUpdate",
    /// A gift lit up in the host's Gift Gallery.
    GiftGallery(GiftGalleryMessage) = "giftGallery",
    GiftPanelUpdate(GiftPanelUpdateMessage) = "giftPanelUpdate",
    /// Asks the page to load the gift panel again, for instance during a PK battle.
    GiftRefresh(GiftRefreshMessage) = "giftRefresh",
    /// Gifts that viewers can now send in this LIVE.
    GiftUnlock(GiftUnlockMessage) = "giftUnlock",
    GoalUpdate(GoalUpdateMessage) = "goalUpdate",
    /// Members of a group LIVE.
    GroupLiveMemberNotify(GroupLiveMemberNotifyMessage) = "groupLiveMemberNotify",
    /// A hint on how to use the LIVE, such as double tap to like: see `scene`.
    Guide(GuideMessage) = "guide",
    /// The boards the host keeps on the screen, with the text the host wrote (`cell_list`). For the board of gift
    /// wishes it only says that it is there: the gifts are in [`Event::ViewerPicksUpdate`].
    HostBoard(HostBoardMessage) = "hostBoard",
    ImDelete(ImDeleteMessage) = "imDelete",
    InRoomBanner(InRoomBannerMessage) = "inRoomBanner",
    /// Asks the page to load its banners again.
    InRoomBannerRefresh(InRoomBannerRefreshMessage) = "inRoomBannerRefresh",
    /// Songs viewers asked the host to sing, with who asked and how often.
    KaraokeReq(KaraokeReqMessage) = "karaokeReq",
    /// Level change of a user; meaning inferred from the names, never seen in captures. See also [`Event::Barrage`].
    LevelUp(LevelUpMessage) = "levelUp",
    Like(LikeMessage) = "like",
    LinkLayer(LinkLayerMessage) = "linkLayer",
    Link(LinkMessage) = "link",
    /// A co-host suggestion or reminder for the host: see `guide_type`.
    LinkMicAnchorGuide(LinkMicAnchorGuideMessage) = "linkMicAnchorGuide",
    LinkMicArmies(LinkMicArmies) = "linkMicArmies",
    LinkMicBattle(LinkMicBattle) = "linkMicBattle",
    LinkMicBattleItemCard(LinkMicBattleItemCard) = "linkMicBattleItemCard",
    /// The punishment time after a PK battle ended.
    LinkMicBattlePunishFinish(LinkMicBattlePunishFinish) = "linkMicBattlePunishFinish",
    LinkMicFanTicketMethod(LinkMicFanTicketMethod) = "linkMicFanTicketMethod",
    LinkMicLayoutState(LinkMicLayoutStateMessage) = "linkMicLayoutState",
    LinkMicMethod(LinkMicMethod) = "linkMicMethod",
    LinkMicOpponentGifts(LinkMicOpponentGifts) = "linkMicOpponentGifts",
    /// Someone's picture in a multi-guest LIVE was enlarged, or put back: see `enlarge_status_syn`.
    LinkScreenChange(LinkScreenChangeMessage) = "linkScreenChange",
    LinkmicBattleNotice(LinkmicBattleNoticeMessage) = "linkmicBattleNotice",
    LinkmicBattleTask(LinkmicBattleTaskMessage) = "linkmicBattleTask",
    LiveGameIntro(LiveGameIntroMessage) = "liveGameIntro",
    LiveIntro(LiveIntroMessage) = "liveIntro",
    /// A Ludo game between the guests of a LIVE: the whole board after each roll and move.
    LudoState(LudoStateMessage) = "ludoState",
    MarqueeAnnouncement(MarqueeAnnouncementMessage) = "marqueeAnnouncement",
    /// A viewer joined.
    Member(MemberMessage) = "member",
    /// TikTok Shop in the LIVE: `action_type` 1 shows a product card, 4 is a stock change.
    OecLiveShopping(OecLiveShoppingMessage) = "oecLiveShopping",
    /// A moderation dialog from TikTok, such as a mute that ended: see `punish_info`. See also [`Event::Bottom`].
    Perception(PerceptionMessage) = "perception",
    /// Tells the page what to show during a multi-guest game, such as another style of name label for the players.
    PersistentExecutorDispatch(PersistentExecutorDispatchMessage) = "persistentExecutorDispatch",
    /// A poll: `message_type` 0 opened (`start_content`), 2 new votes (`update_votes_content`), 1 closed
    /// (`end_content`).
    Poll(PollMessage) = "poll",
    PrivilegeAdvance(PrivilegeAdvanceMessage) = "privilegeAdvance",
    QuestionNew(QuestionNewMessage) = "questionNew",
    /// A viewer moved up among the top viewers, with the sentence TikTok shows for it.
    RankText(RankTextMessage) = "rankText",
    /// The hourly, daily and other rankings of hosts: a new period started, or the host's place in them.
    RankUpdate(RankUpdateMessage) = "rankUpdate",
    Room(RoomMessage) = "room",
    /// A message was pinned in the chat, or unpinned: see `action`.
    RoomPin(PinMessage) = "roomPin",
    /// Periodic audience update: viewers now, total, top gifters.
    RoomUserSeq(RoomUserSeqMessage) = "roomUserSeq",
    /// A check of the room by TikTok: only `action` 3 and then 4 were captured.
    RoomVerify(RoomVerifyMessage) = "roomVerify",
    /// Follow, share, repost: see [`SocialMessage::is_follow`](crate::SocialMessage::is_follow).
    Social(SocialMessage) = "social",
    /// A reaction sent to someone on stage, shown for `show_time_ms`.
    StageReaction(StageReactionMessage) = "stageReaction",
    /// The host's video stream changed state (3 = stopped). Not the end of the LIVE, which is [`Event::Ended`].
    StreamStatus(StreamStatusMessage) = "streamStatus",
    /// Someone subscribed (Super Fan).
    SubNotify(SubNotifyMessage) = "subNotify",
    /// A viewer who is not logged in joined; logged-in viewers arrive as [`Event::Member`].
    UnauthorizedMember(UnauthorizedMemberMessage) = "unauthorizedMember",
    UpdateShareRevenueNotice(UpdateShareRevenueNoticeMessage) = "updateShareRevenueNotice",
    /// The host's list of gifts and what they do for each (`customized_desc`), with the coins each has brought in
    /// (`score`).
    ViewerPicksUpdate(ViewerPicksUpdateMessage) = "viewerPicksUpdate",
}

impl Event {
    /// One room message → event. Never drops anything: unknown types and messages that fail to decode become
    /// `Unknown`.
    pub fn from_message(method: &str, body: &[u8]) -> Event {
        typed(method, body).unwrap_or_else(|| Event::Unknown { method: method.into(), fields: fields_json(body) })
    }
}

// ---- Schema-less view of any message ----

fn varint(b: &[u8], at: &mut usize) -> Option<u64> {
    let mut v = 0u64;
    for shift in (0..64).step_by(7) {
        let byte = *b.get(*at)?;
        *at += 1;
        v |= u64::from(byte & 0x7f) << shift;
        if byte < 0x80 {
            return Some(v);
        }
    }
    None
}

enum Wire<'a> {
    Int(u64),
    Bytes(&'a [u8]),
}

/// (field number, value) pairs; `None` when the bytes are not a well-formed message.
fn parse(b: &[u8]) -> Option<Vec<(u64, Wire<'_>)>> {
    let mut at = 0;
    let mut out = Vec::new();
    while at < b.len() {
        let key = varint(b, &mut at)?;
        let (field, ty) = (key >> 3, key & 7);
        if field == 0 {
            return None;
        }
        let v = match ty {
            0 => Wire::Int(varint(b, &mut at)?),
            1 | 5 => {
                let n = if ty == 1 { 8 } else { 4 };
                let chunk = b.get(at..at + n)?;
                at += n;
                let mut raw = [0u8; 8];
                raw[..n].copy_from_slice(chunk);
                Wire::Int(u64::from_le_bytes(raw))
            }
            2 => {
                let n = usize::try_from(varint(b, &mut at)?).ok()?;
                let chunk = b.get(at..at.checked_add(n)?)?;
                at += n;
                Wire::Bytes(chunk)
            }
            _ => return None,
        };
        out.push((field, v));
    }
    Some(out)
}

fn value(w: &Wire, depth: u8) -> Value {
    match w {
        // Above 2^53 JavaScript loses precision: keep big numbers as strings.
        Wire::Int(n) if *n > (1 << 53) => json!(n.to_string()),
        Wire::Int(n) => json!(n),
        Wire::Bytes(b) => match std::str::from_utf8(b) {
            Ok(s) if !s.chars().any(|c| c.is_control() && c != '\n' && c != '\t') => json!(s),
            _ if depth < 12 => {
                object(b, depth + 1).unwrap_or_else(|| json!(b.iter().map(|x| format!("{x:02x}")).collect::<String>()))
            }
            _ => Value::Null,
        },
    }
}

fn object(b: &[u8], depth: u8) -> Option<Value> {
    let mut map = Map::new();
    for (field, w) in parse(b)? {
        let v = value(&w, depth);
        match map.get_mut(&field.to_string()) {
            Some(Value::Array(a)) => a.push(v),
            Some(prev) => *prev = json!([prev.take(), v]),
            None => {
                map.insert(field.to_string(), v);
            }
        }
    }
    Some(Value::Object(map))
}

fn fields_json(b: &[u8]) -> Value {
    object(b, 0).unwrap_or_else(|| Value::Object(Map::new()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(field: u64, b: &[u8]) -> Vec<u8> {
        let mut out = vec![(field << 3 | 2) as u8, b.len() as u8];
        out.extend_from_slice(b);
        out
    }

    #[test]
    fn unknown_keeps_every_field() {
        // field 1 = 150 (varint 0x96 0x01), field 2 = "hi", field 3 = nested { 1: 7 }, field 4 repeated
        let mut b = vec![0x08, 0x96, 0x01];
        b.extend(bytes(2, b"hi"));
        b.extend(bytes(3, &[0x08, 7]));
        b.extend([0x20, 1, 0x20, 2]);
        let ev = Event::from_message("WebcastSomethingNew", &b);
        let Event::Unknown { method, fields } = &ev else { panic!() };
        assert_eq!(method, "WebcastSomethingNew");
        assert_eq!(*fields, json!({ "1": 150, "2": "hi", "3": { "1": 7 }, "4": [1, 2] }));
    }

    #[test]
    fn room_pin_is_typed() {
        let b = im::PinMessage { pin_msg_id: 7, ..Default::default() }.encode_to_vec();
        assert!(matches!(Event::from_message("WebcastRoomPinMessage", &b), Event::RoomPin(m) if m.pin_msg_id == 7));
    }

    #[test]
    fn kind_matches_json() {
        let evs = [
            Event::Connecting { attempt: 0 },
            Event::Connected { room_id: "1".into(), host: Host::default() },
            Event::Failed { attempt: 0, error: Error::NotLive },
            Event::Disconnected,
            Event::Reconnecting { attempt: 1, delay: Duration::ZERO },
            Event::Ended,
            Event::Stopped { reason: StopReason::Ended },
            Event::Unknown { method: "x".into(), fields: Value::Null },
        ];
        for e in evs.into_iter().chain(every_room_event()) {
            assert_eq!(serde_json::to_value(&e).unwrap()["type"], e.kind());
        }
    }
}
