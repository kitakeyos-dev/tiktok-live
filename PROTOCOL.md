# Protocol notes

Two sources, both TikTok's own: the connection was found by experiment against live TikTok servers (December 2026),
starting from a bare request and adding only what the server asked for; the message schema is the one TikTok's web
client carries (section 4), checked against captured messages.

## 1. Room lookup — one request

`GET https://www.tiktok.com/api-live/user/room/?uniqueId=<handle>&aid=1988&sourceType=54`

- Required: `uniqueId`, `aid=1988`, `sourceType=54`, and a desktop browser `User-Agent` (any other UA gets
  `statusCode 19881005 params_error`). No cookies needed.
- `statusCode`: `0` ok, `19881007` (`user_not_found`) unknown handle, `19881005` bad params.
- `data.user.roomId` — room id (string of digits). Present even when offline (last room).
- `data.liveRoom.status` (also `data.user.status`): `2` live, `4` not live.
- `data.user.nickname`, `data.user.avatarThumb` — host display name and avatar.
- Replaces both the page scrape and `webcast/room/info` (that endpoint also works with just `room_id` + `aid=1988`,
  but is not needed).

## 2. Cookie

`GET https://www.tiktok.com/live` with a browser UA sets `ttwid` (also `tt_csrf_token`, `tt_chain_token`).
`/`, `/robots.txt` and `webcast/room/info` do not set it. Only `ttwid` is needed for the WebSocket.

## 3. WebSocket

`wss://webcast-ws.tiktok.com/webcast/im/ws_proxy/ws_reuse_supplement/?room_id=<id>&aid=1988&device_platform=web&live_id=12&ws_direct=1&version_code=<any>`
with header `Cookie: ttwid=<value>`.

Minimal set found by removing parameters one at a time from a working URL; the server says what is missing:

| removed | server answer (`handshake-msg` header) |
|---|---|
| `aid` | `illegal app_id` |
| `device_platform` | `empty device` |
| `ws_direct` | `illegal secret key` |
| `version_code` | `DEVICE_BLOCKED` (any value works: `1`, `270000`, `999999`) |
| `live_id` | connects, but no frames arrive |
| cookie | `http: named cookie not present` |

- A `User-Agent` header is required: without one the answer is `DEVICE_BLOCKED` (the first minimization run
  missed this because the Python client always sends its own UA). A successful handshake carries `handshake-msg: OK`.
- Optional `compress=gzip` makes payloads gzip (~5x smaller).
- Do **not** send `client_enter=1`: with it the server waits for a client "enter" frame before pushing.
- Keep-alive: the server closes with `1000 client_ping_timeout` after ~20 s without a client frame. WebSocket
  pings do not count. **Any binary frame counts — an empty one is enough.** Sending `b""` every 8 s kept a
  connection alive for 150 s+ with no acks at all.
- `DEVICE_BLOCKED` happens now and then; a fresh `ttwid` (repeat step 2) usually clears it.

### Frames (server → client), protobuf `webcast.im.PushFrame`

| field | type | observed |
|---|---|---|
| 1 | varint | 1 for the first frame, 2 after |
| 2 | varint | 64-bit id, increases per frame |
| 3 | varint | 8888 |
| 4 | varint | 8 |
| 5 | repeated message {1: key, 2: value} | `compress_type=gzip`, `im_cursor`, `with_sys_msg`... |
| 6 | string | `pb` |
| 7 | string | `im_enter_room_resp` (first frame) then `msg` |
| 8 | bytes | payload, gzip when `compress=gzip` (starts `1f 8b 08`) |

### Payload (after gunzip), `webcast.im.Response`

Field names below are TikTok's (`SeqID`, `LogID`, `service`, `method`, `headers`, `payload_encoding`, `payload_type`,
`payload` for the frame; `messages`, `cursor`, `fetch_interval`, `now`, `need_ack`, `push_server`... for the payload).

| field | type | observed |
|---|---|---|
| 1 | repeated message | one room message each: {1: method name string e.g. `WebcastChatMessage`, 2: message bytes, 3: varint id} |
| 2 | string | cursor `1797482606284_1_0_0_0_0` |
| 3 | varint | 1000 (poll interval ms, unused by a socket client) |
| 4 | varint | server time ms |
| 8, 9 | varint | flags |

## 4. Room messages

**Schema.** TikTok's web client ships its protobuf schema as protobufjs JSON descriptors inside the tiktok.com/live
script bundles: about 3,200 message types and 1,300 enums under `webcast.im`, `webcast.data` and
`tikcast.linkmic.*`, with TikTok's own names. The `.proto` files in `proto/` are that schema, written out for the
message types of every method seen in captures (plus `EmoteChatMessage`, `FansclubMessage`, `LevelUpMessage`,
`QuestionNewMessage`, `SubNotifyMessage`) and everything they reference: about 860 messages, 4,600 fields, 340 enums.
Fields that never occurred in the captures are marked `// unverified`; known meanings are written as comments.

`src/proto/` is generated from `proto/` by `cargo run --manifest-path tools/protogen/Cargo.toml` (prost-build with
protox, so no `protoc` is needed). Before writing the `.proto` files, every captured message was walked alongside
the schema, checking wire types, UTF-8 strings and unknown field numbers: 2,242 messages of 72 methods from over
ten channels, no wrong type and six unknown numbers (`EnvelopeMessage.EnvelopeInfo` 19, `GiftTrayInfo` 17 and 18,
`LudoPlayerState` 11 and 12, `LudoStateMessage` 4). (The extraction
and check scripts read TikTok's bundles and are not part of this repository.)

Meanings checked against real messages:

- `Emote.package_id`: an id or `fansclub`; `Emote.emote_scene` was 2 (fan club) in every capture that had it.
- `User.follow_info.follow_status`: 1 follows the host, 2 follows each other.
- `BadgeStruct.scene_type`: 1 moderator, 6 top gifter, 8 TikTok level, 10 fan club; the level is
  `privilege_log_extra.level` (text).
- `ChatMessage.emotes[].index`: character position in `content`, which holds a space where each emote goes.
- `GiftMessage.fan_ticket_count` equals the coins the message adds; `repeat_count` is the streak total so far;
  `repeat_end` is 1 on the streak's last message; `group_id` is the same for the whole streak.
- `SocialMessage.common.display_text.key` tells follow (`..._follow_...`), share (`..._share`) and repost apart.
- `ControlMessage.action`: 1 the host paused (captured with `extra.source` `app_pause`), 2 the host is back, 3 the LIVE
  ended, 4 TikTok ended it (captured with "Your LIVE was discontinued due to inactivity."). TikTok's page treats 3 and
  4 alike.
- Method `WebcastRoomPinMessage` carries type `PinMessage`, the only method whose type has another name.
  `pin_msg_id` equals its own `common.msg_id`, not the id of the pinned message; `display_duration` was always 60.
- `UnauthorizedMemberMessage`: a viewer who is not logged in joined; the name is `nick_name_prefix` (`Viewer%s`)
  filled with `nick_name` (digits).
- Group LIVE: `GiftMessage.to_member_id` / `to_member_nickname` name the member a gift is for;
  `GroupLiveMemberNotifyMessage` lists the members; `CompetitionRankListMessage` ranks them (`competition_type` 54,
  `GroupRankList`), and the entry with `state` 2 (perform) moves from member to member.
- `LinkMicBattlePunishFinish` came 3 minutes after the PK battle's `end_time_ms`: the punishment time is over.
- `OecLiveShoppingMessage` (TikTok Shop): `action_type` 1 shows the card of `pop_product`, 4 is a stock change of
  `product_snap_shot`. Its other actions (vouchers, flash sales, auctions) were not captured.
- `CommentTrayMessage`: the same comment posted by many viewers, `count` growing under one `tray_id`; those chat
  messages have `is_on_comment_tray`.
- `GiftGalleryMessage.msg_type` 1: `user` lit up `gift_info.gift` in the gallery of `to_user`.
- `GiftMessage.is_first_sent`: the text reads "the first Gift they've ever sent!". `match_info.multiplier_value` 5 with
  `multiplier_type` 1: a gift counted five times in a PK battle.
- `ViewerPicksUpdateMessage`: the host's list of gifts, each with what they do for it (`customized_desc`) and `score`,
  the coins it has brought in (always a multiple of `gift_price`). `update_type` 2 repeats the whole list while it
  runs, 4 ends it.
- `HostBoardMessage`: boards on the host's screen. `biz_type` `viewer_wishes` is the list above; `pcs` is a board of the
  host's own, its text in `cell_list`.
- `RankTextMessage.scene` 1: `cur_user_id` went from place `owner_idx_before_update` to `owner_idx_after_update` among
  the top viewers.
- `LudoStateMessage.payload`: `cycle` is the roll and move just made, `snapshot` the board after it. The schema has no
  name for `LudoPlayerState` 11 (avatar address) and 12 (nickname) or for `LudoStateMessage` 4 (equal to
  `snapshot.revision`).
- `BattleGameplayMessage.challenge_info`: a challenge offered to both hosts of a PK battle ("Icy Clash").
- `GiftTrayInfo` 17 held the text `goal_reached` and 18 an image address; the schema has no name for either.
- `CompetitionMessage`, a match inside one LIVE (`biz_common.type` 52, `GroupShow`): `type` 3 `start`, 6 `score_change`
  after gifts, 5 `settle_end` a few seconds after `end_timestamp`, with `result` 1 won, 2 lost. Each team lists at most
  its three top `contributors`.
- `CaptionMessage`: one message per language for the same `sentence_id`; the translations of a sentence can be split
  over several messages.
- `PollMessage.message_type`: 0 opened, 2 new votes, 1 closed. An option left out of `votes` has none yet; `user_cnt`
  is how many viewers voted, and each option lists at most three of them.
- `RankUpdateMessage`: `updates` said that a new ranking period started (`animation_info`), hourly or daily by
  `rank_type`, with `countdown` the seconds left in it.
- `BottomMessage.biz_type` 6 with `punish_info.punish_type` `risk_notice`: a warning about `violation_user_id`; the
  message carries no text of its own.
- `AccessRecallMessage` with `scene` `GIFT` and text key `ttlive_giftAccess_suspend_toast`: gifts suspended for `duration`
  seconds (600), until `end_time`.
- `GiftRefreshMessage`: load the gift panel again, after a random delay between `timing.delay_min_ms` and
  `delay_max_ms`; `scene_ctx` names the PK battle that caused it.
- `PrivilegeUserStateChangeMessage` was captured twice (two user ids, a 1 and a 1000), but the web client has no schema
  for it.
- `MultiGuestSocialGameBollMessage`, another game between guests (`game_id` 3002, Ludo is 3001), is left without a
  type on purpose: the schema leaves its payload empty, while `Event::Unknown` keeps the fields by number.
- `LinkScreenChangeMessage.message_type` 2: `enlarge_status_syn.is_enlarge` 1 enlarged the picture of
  `target_linkmic_id`, 0 put it back; `operator_info` is who did it.
- `PerceptionMessage.punish_info.punish_type` `muting_cancel`: the mute of `violation_uid` was lifted.
- `StageReactionMessage`: `reaction_id` is an id only; the message has no picture of the reaction.
- `ViewerPicksUpdateMessage` can belong to a game: `extra.game_interaction` of the list names the game, that of a gift
  the effect it has there.
- `GiftCollectionUpdateMessage` came when all variants of the gift "Travel with You" were collected ("completed a
  round-the-world tour"): `gift.random_effect_info.random_gift_panel_banner` has `collect_num` of `target_num`.
- `BarrageMessage.msg_type` 9 with `sub_type` `user_level_entrance`, 10 with `fans_upgrade`.

Gift streak example (one sender, "Rose", price 1): messages with (`fan_ticket_count`, `repeat_count`) = (1,1) (2,3) (2,5) then a last one
with `repeat_end` 1, `repeat_count` 5 and no `fan_ticket_count`.
