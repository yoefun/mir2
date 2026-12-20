use super::*;
use crystal_server_core::{account::StoreError, world::quest_runtime::QuestAction};
use crystal_shared_proto::login::{CAcceptQuest, CFinishQuest};

fn quest_bag(p: &Pair, id: i32) -> usize {
    p.client
        .play
        .user
        .as_ref()
        .unwrap()
        .quest_inventory
        .iter()
        .flatten()
        .filter(|i| i.item_index == id)
        .map(|i| usize::from(i.count))
        .sum()
}
fn bag(p: &Pair, id: i32) -> usize {
    p.client
        .play
        .bag
        .inventory
        .iter()
        .flatten()
        .filter(|i| i.item_index == id)
        .map(|i| usize::from(i.count))
        .sum()
}

#[test]
fn pickup_carry_turn_in_abandon_and_restore_use_separate_inventories() {
    let h = Setup::with_quests(true);
    let mut p = h.player();
    let play = &p.client.play;
    let q = &play.social.quests[&1];
    assert_eq!((q.npc, q.finish_npc), (npc_object_id(3), npc_object_id(4)));
    assert_eq!(q.title, "助手的请求");
    assert!(
        q.detail[0].contains("边境村") && q.tasks[0].contains("食人花叶"),
        "{q:?}"
    );
    assert!(play.quest_visible(1) && !play.quest_visible(2));
    assert_eq!(q.fixed, [(658, 1)]);
    let prev = bag(&p, 658);
    let wrong = CAcceptQuest {
        npc_index: npc_object_id(4),
        quest_index: 1,
    }
    .encode()
    .unwrap();
    assert!(!p.send(wrong).contains(&Id::ChangeQuest));
    assert!(!p.act(Action::AcceptQuest(2)).contains(&Id::ChangeQuest));
    let ids = p.act(Action::AcceptQuest(1));
    assert!(
        ids.contains(&Id::GainedQuestItem) && ids.last() == Some(&Id::ChangeQuest),
        "{ids:?}"
    );
    assert_eq!(quest_bag(&p, 1111), 5);
    assert_eq!(bag(&p, 1111), 0);
    assert!(p.client.play.social.ready.contains(&1));
    assert!(!p.act(Action::AcceptQuest(1)).contains(&Id::GainedQuestItem));
    assert!(p
        .act(Action::AbandonQuest(1))
        .contains(&Id::DeleteQuestItem));
    assert_eq!(quest_bag(&p, 1111), 0);
    p.act(Action::AcceptQuest(1));
    p.logout();
    p.enter();
    assert_eq!(quest_bag(&p, 1111), 5);
    assert!(p.client.play.social.ready.contains(&1));
    let ids = p.act(Action::FinishQuest(1));
    let mut iter = ids.iter();
    for want in [
        Id::CompleteQuest,
        Id::ChangeQuest,
        Id::DeleteQuestItem,
        Id::GainedItem,
        Id::UserSlotsRefresh,
        Id::GainExperience,
    ] {
        assert!(iter.any(|&i| i == want), "missing {want:?} in {ids:?}");
    }
    assert_eq!(bag(&p, 658), prev + 1);
    assert_eq!(quest_bag(&p, 1111), 0);
    assert!(p.client.play.quest_visible(2) && !p.client.play.quest_visible(1));
    assert_eq!(p.client.play.social.completed, [1]);
    p.logout();
    p.enter();
    assert_eq!(p.client.play.social.completed, [1]);
    assert!(!p.act(Action::FinishQuest(1)).contains(&Id::GainedItem));
    assert!(!p.act(Action::AcceptQuest(1)).contains(&Id::ChangeQuest));
    assert_eq!(bag(&p, 658), prev + 1);
}

#[test]
fn quest_drop_only_when_needed_and_choice_is_a_list_position() {
    let h = Setup::with_quests(true);
    let mut p = h.player();
    assert!(!h.world.lock().unwrap().grant_quest_drop(1, 1112));
    p.act(Action::AcceptQuest(1));
    p.act(Action::FinishQuest(1));
    p.act(Action::AcceptQuest(2));
    assert!(!p.act(Action::FinishQuest(2)).contains(&Id::CompleteQuest));
    assert!(!p.client.play.social.ready.contains(&2));
    let before = p.client.play.user.as_ref().unwrap().gold;
    {
        let mut world = h.world.lock().unwrap();
        assert!(world.grant_quest_drop(1, 1112));
        assert!(!world.grant_quest_drop(1, 1112));
    }
    let ids = p.tick(50);
    assert!(
        ids.contains(&Id::GainedQuestItem) && ids.contains(&Id::ChangeQuest),
        "{ids:?}"
    );
    assert_eq!(quest_bag(&p, 1112), 1);
    assert!(p.client.play.social.ready.contains(&2));
    p.act(Action::FinishQuest(2));
    assert_eq!(quest_bag(&p, 1112), 0);
    assert_eq!(p.client.play.user.as_ref().unwrap().gold, before + 200);
    assert_eq!(bag(&p, 1171), 1);
    assert_eq!(bag(&p, 404), 1);
    p.act(Action::AcceptQuest(3));
    assert_eq!(p.client.play.social.quests[&3].select, [(1172, 1)]);
    for selected_item_index in [-1, 1, 1172] {
        let bad = CFinishQuest {
            quest_index: 3,
            selected_item_index,
        }
        .encode()
        .unwrap();
        assert!(!p.send(bad).contains(&Id::CompleteQuest));
    }
    assert_eq!(bag(&p, 1172), 0);
    p.act(Action::ChooseReward(3, 0));
    assert_eq!(bag(&p, 1172), 1);
    assert_eq!(p.client.play.social.completed, [1, 2, 3]);
}

#[test]
fn kills_survive_reconnect_and_rejected_commit_leaves_everything_untouched() {
    let h = Setup::with_quests(true);
    let mut p = h.player();
    p.act(Action::AcceptQuest(5));
    for _ in 0..9 {
        assert!(h.world.lock().unwrap().apply_quest_kill_for_player(1, 30));
    }
    p.tick(50);
    assert!(p.client.play.social.active[&5]
        .iter()
        .any(|s| s.contains("9/10")));
    p.logout();
    p.enter();
    assert!(p.client.play.social.active[&5]
        .iter()
        .any(|s| s.contains("9/10")));
    {
        let mut world = h.world.lock().unwrap();
        assert!(world.apply_quest_kill_for_player(1, 30));
        assert!(!world.apply_quest_kill_for_player(1, 30));
        for _ in 0..10 {
            assert!(world.apply_quest_kill_for_player(1, 39));
        }
    }
    p.tick(50);
    assert!(p.client.play.social.ready.contains(&5));
    {
        let mut w = h.world.lock().unwrap();
        let saved = w.quest_journal(1).unwrap();
        let assets = w.player_items(1).unwrap().0.slots;
        let xp = w.player_experience(1);
        let failure = w.quest_action(1, 5, QuestAction::Finish(-1), |_, _, _| {
            Err(StoreError::Sqlite("模拟提交失败".into()))
        });
        assert!(failure.is_err());
        assert_eq!(w.quest_journal(1).unwrap(), saved);
        assert_eq!(w.player_items(1).unwrap().0.slots, assets);
        assert_eq!(w.player_experience(1), xp);
        assert!(w.drain_quest_updates(1).is_empty());
    }
    p.act(Action::FinishQuest(5));
    assert_eq!(p.client.play.social.completed, [5]);
    assert_eq!(bag(&p, 1176), 1);
    assert!(p.client.play.quest_visible(6));
}

#[test]
fn quest_progress_uses_the_real_delivery_npc_after_reconnect_and_preserves_custom_directions() {
    for (source, expected) in [
        (
            "Deliver Leaves to CraftsLady",
            "前往比奇省（6，11），找工艺师 朱德交付。",
        ),
        (
            "把树叶送到 CraftsLady 那里。",
            "前往比奇省（6，11），找工艺师 朱德交付。",
        ),
        ("请到村口的井边等我。", "请到村口的井边等我。"),
    ] {
        let h = Setup::configure(true, |db| {
            // 测试地图将交付 NPC 移到了 (6, 11)。导入须用新位置替换旧库预译文字。
            db.quest_infos
                .iter_mut()
                .find(|q| q.id.0 == 1)
                .unwrap()
                .goto_message = source.into();
            db.apply_classic_rules();
        });
        let mut p = h.player();
        let ids = p.act(Action::AcceptQuest(1));
        assert!(ids.contains(&Id::ChangeQuest), "{ids:?}");
        let check = |p: &Pair| {
            let social = &p.client.play.social;
            assert_eq!(social.active[&1].last().map(String::as_str), Some(expected));
            assert_eq!(social.quests[&1].finish_npc, npc_object_id(4));
            assert_eq!(social.quests[&1].tasks, ["把5片食人花叶交给工艺师朱德。"]);
        };
        check(&p);
        p.logout();
        p.enter();
        check(&p);
    }
}
