//! Lightweight keyed rows for the visible message window.
use std::{
    collections::{HashMap, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    rc::Rc,
};

use gilvave_core::{
    dto::{messages::MessageView, servers::MemberView, users::friends::FriendView},
    ids::{MessageId, UserId},
};

use crate::{
    components::features::chat::chat_scroll::format_date_divider, utils::get_local_offset,
};

#[derive(Default)]
pub(super) struct Avatars {
    by_id: HashMap<UserId, Rc<str>>,
    by_name: HashMap<String, Rc<str>>,
    names: HashMap<UserId, Rc<str>>,
}

impl Avatars {
    pub fn new(
        members: &[Rc<MemberView>],
        friends: &[FriendView],
        me: Option<UserId>,
        username: &str,
        display_name: &str,
        avatar: &str,
    ) -> Self {
        let capacity = members.len() + friends.len() + 1;
        let mut avatars = Self {
            by_id: HashMap::with_capacity(capacity),
            by_name: HashMap::with_capacity(capacity),
            names: HashMap::with_capacity(capacity),
        };
        for member in members {
            let label = member.display_name();
            avatars.insert(Some(member.user_id), &member.username, label, &member.avatar);
        }
        for friend in friends {
            let label = if friend.display_name.is_empty() {
                &friend.username
            } else {
                &friend.display_name
            };
            avatars.insert(Some(friend.id), &friend.username, label, &friend.avatar);
        }
        let my_label = if display_name.is_empty() {
            username
        } else {
            display_name
        };
        avatars.insert(me, username, my_label, avatar);
        avatars
    }

    fn insert(&mut self, id: Option<UserId>, username: &str, display_name: &str, url: &str) {
        if let Some(id) = id
            && !display_name.is_empty()
        {
            self.names.insert(id, display_name.into());
        }
        if url.is_empty() {
            return;
        }
        let url: Rc<str> = url.into();
        if let Some(id) = id {
            self.by_id.insert(id, Rc::clone(&url));
        }
        if !display_name.is_empty() && display_name != username {
            self.by_name.insert(display_name.to_owned(), Rc::clone(&url));
        }
        self.by_name.insert(username.to_owned(), url);
    }

    fn for_author(&self, msg: &MessageView) -> Option<Rc<str>> {
        msg.author_id
            .and_then(|id| self.by_id.get(&id))
            .or_else(|| self.by_name.get(&msg.author_name))
            .cloned()
    }

    fn name_for_author(&self, msg: &MessageView) -> Option<Rc<str>> {
        msg.author_id.and_then(|id| self.names.get(&id)).cloned()
    }
}

// Sycamore clones every entry when diffing the list. Fetch the body only when mounting a row.
#[derive(Clone, PartialEq)]
pub struct EnrichedMessage {
    pub index: usize,
    pub key: RowKey,
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct RowKey {
    pub id: MessageId,
    revision: u64,
    pub author_name: Option<Rc<str>>,
    pub avatar_url: Option<Rc<str>>,
    pub is_first: bool,
    pub date_divider: Option<Rc<str>>,
    pub is_unread_divider: bool,
}

pub(super) fn compute_enriched_messages(
    msgs: &[MessageView],
    avatars: &Avatars,
    unread_marker: Option<MessageId>,
) -> Vec<EnrichedMessage> {
    let offset = get_local_offset();
    let mut rows: Vec<EnrichedMessage> = Vec::with_capacity(msgs.len());
    let mut previous: Option<(&MessageView, time::Date)> = None;
    for (index, msg) in msgs.iter().enumerate() {
        let date = msg.created_at.to_offset(offset).date();
        let new_day = previous.is_none_or(|(_, day)| day != date);
        let is_first = new_day
            || previous.is_none_or(|(prev, _)| {
                prev.author_id != msg.author_id
                    || prev.author_name != msg.author_name
                    || msg.created_at - prev.created_at > time::Duration::minutes(5)
            });
        let mut revision = DefaultHasher::new();
        msg.hash(&mut revision);
        rows.push(EnrichedMessage {
            index,
            key: RowKey {
                id: msg.id,
                revision: revision.finish(),
                author_name: avatars.name_for_author(msg),
                avatar_url: if is_first {
                    avatars.for_author(msg)
                } else {
                    None
                },
                is_first,
                date_divider: new_day.then(|| format_date_divider(date).into()),
                is_unread_divider: unread_marker == Some(msg.id),
            },
        });
        previous = Some((msg, date));
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use gilvave_core::ids::ChannelId;

    #[test]
    fn appending_to_a_group_keeps_the_previous_attachment_mounted() {
        let avatars = Avatars::default();
        let video = MessageView {
            id: MessageId::new(),
            channel_id: ChannelId::new(),
            author_id: Some(UserId::new()),
            author_name: "Alice".into(),
            content: "![clip](https://example.org/clip.webm)".into(),
            edited: false,
            reply_to_id: None,
            forwarded_from: None,
            created_at: time::OffsetDateTime::UNIX_EPOCH,
            delivery: Default::default(),
        };
        let next = MessageView {
            id: MessageId::new(),
            content: "caption".into(),
            ..video.clone()
        };
        let mut messages = [video, next];
        let before = compute_enriched_messages(&messages[..1], &avatars, None);
        let after = compute_enriched_messages(&messages, &avatars, Some(messages[1].id));
        assert!(before[0].key == after[0].key);
        assert!(after[1].key.is_unread_divider);
        assert!(!after[1].key.is_first);

        messages[0].content = "updated".into();
        let edited = compute_enriched_messages(&messages, &avatars, None);
        assert!(before[0].key != edited[0].key);
    }

    #[test]
    fn display_name_update_rekeys_existing_messages() {
        let uid = UserId::new();
        let msg = MessageView {
            id: MessageId::new(),
            channel_id: ChannelId::new(),
            author_id: Some(uid),
            author_name: "old_nick".into(),
            content: "hi".into(),
            edited: false,
            reply_to_id: None,
            forwarded_from: None,
            created_at: time::OffsetDateTime::UNIX_EPOCH,
            delivery: Default::default(),
        };
        let old_avatars = Avatars::new(&[], &[], Some(uid), "old_nick", "Old Name", "");
        let new_avatars = Avatars::new(&[], &[], Some(uid), "old_nick", "New Name", "");
        let old_rows = compute_enriched_messages(std::slice::from_ref(&msg), &old_avatars, None);
        let new_rows = compute_enriched_messages(std::slice::from_ref(&msg), &new_avatars, None);
        assert_eq!(old_rows[0].key.author_name.as_deref(), Some("Old Name"));
        assert_eq!(new_rows[0].key.author_name.as_deref(), Some("New Name"));
        assert!(old_rows[0].key != new_rows[0].key);
    }
}
