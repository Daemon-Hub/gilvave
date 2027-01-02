use std::{collections::HashMap, rc::Rc};

use gilvave_core::{dto::servers::MemberView, ids::UserId};
use sycamore::prelude::*;

use crate::components::common::{ServerContext, VoiceContext};

pub(super) fn setup_voice_avatar_effect(servers: ServerContext, voice: VoiceContext) {
    let participants = create_selector(move || {
        voice.participants.with(|people| {
            people
                .iter()
                .map(|person| person.user_id)
                .collect::<Vec<_>>()
        })
    });
    create_effect(move || {
        let participants = participants.get_clone();
        let mut avatars = servers.voice_avatars.get_clone_untracked();
        servers
            .members
            .with(|members| refresh_avatars(&mut avatars, &participants, members));
        if servers.voice_avatars.with_untracked(|old| *old != avatars) {
            servers.voice_avatars.set(avatars);
        }
    });
}

fn refresh_avatars(
    avatars: &mut HashMap<UserId, String>,
    participants: &[UserId],
    members: &[Rc<MemberView>],
) {
    if participants.is_empty() {
        *avatars = HashMap::new();
        return;
    }
    // A call survives server navigation, so keep only its participants' fallback URLs.
    avatars.retain(|user_id, _| participants.contains(user_id));
    for member in members {
        if participants.contains(&member.user_id) {
            if member.avatar.is_empty() {
                avatars.remove(&member.user_id);
            } else {
                avatars.insert(member.user_id, member.avatar.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(id: u128, avatar: &str) -> Rc<MemberView> {
        Rc::new(MemberView {
            user_id: UserId::from(gilvave_core::uuid::Uuid::from_u128(id)),
            username: format!("user {id}"),
            display_name: String::new(),
            avatar: avatar.to_owned(),
        })
    }

    #[test]
    fn retains_call_avatars_across_servers_and_removes_departed_users() {
        let first = member(1, "first.png");
        let second = member(2, "second.png");
        let other = member(3, "other.png");
        let participants = [first.user_id, second.user_id];
        let mut avatars = HashMap::new();
        refresh_avatars(
            &mut avatars,
            &participants,
            &[first.clone(), second.clone(), other.clone()],
        );
        assert_eq!(avatars.len(), 2);
        refresh_avatars(&mut avatars, &participants, &[other]);
        assert_eq!(
            avatars.get(&first.user_id).map(String::as_str),
            Some("first.png")
        );
        refresh_avatars(&mut avatars, &[second.user_id], &[]);
        assert!(!avatars.contains_key(&first.user_id));
        assert_eq!(avatars.len(), 1);
        refresh_avatars(&mut avatars, &[], &[]);
        assert!(avatars.is_empty());
        assert_eq!(avatars.capacity(), 0);
    }

    #[test]
    fn replaces_or_clears_avatars_only_for_current_participants() {
        let original = member(1, "old.png");
        let participants = [original.user_id];
        let mut avatars = HashMap::new();
        refresh_avatars(&mut avatars, &participants, &[original]);
        refresh_avatars(
            &mut avatars,
            &participants,
            &[member(1, "new.png"), member(2, "unused.png")],
        );
        assert_eq!(
            avatars.get(&participants[0]).map(String::as_str),
            Some("new.png")
        );
        assert_eq!(avatars.len(), 1);
        refresh_avatars(&mut avatars, &participants, &[member(1, "")]);
        assert!(avatars.is_empty());
    }
}
