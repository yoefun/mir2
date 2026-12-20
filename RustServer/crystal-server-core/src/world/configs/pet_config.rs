use once_cell::sync::Lazy;
use std::collections::HashMap;

use crate::world::types::{PetKind, PetSkillId};

#[derive(Clone, Debug)]
pub struct PetTemplate {
    pub kind: PetKind,
    pub monster_index: i32,
    pub monster_name: &'static str,
    pub max_count_per_owner: u8,
    pub life_time_ms: i64,
    pub follow_distance: i32,
    pub leash_distance: i32,
    pub attack_range: i32,
    pub primary_skill: PetSkillId,
    pub persistent: bool,
}

static PET_TEMPLATES: Lazy<HashMap<PetKind, PetTemplate>> = Lazy::new(|| {
    let mut map = HashMap::new();

    map.insert(
        PetKind::TaoistHolyDeva,
        PetTemplate {
            kind: PetKind::TaoistHolyDeva,
            // Use the concrete MonsterInfo index for HolyDeva from the
            // original DB so we do not depend on name-based lookup here.
            // See monsters_translation.csv: Monster_HolyDeva;12;HolyDeva;...
            monster_index: 12,
            monster_name: "HolyDeva",
            max_count_per_owner: 1,
            life_time_ms: 0,
            follow_distance: 3,
            // Match C# pet recall distance based on Globals.DataRange (16)
            // so pets do not rubber-band while chasing.
            leash_distance: 16,
            // HolyDeva uses a 6-tile attack range in C#.
            attack_range: 6,
            primary_skill: PetSkillId::HolyDevaBolt,
            persistent: false,
        },
    );

    map.insert(
        PetKind::TaoistShinsu,
        PetTemplate {
            kind: PetKind::TaoistShinsu,
            // Use the concrete MonsterInfo index for Shinsu from the
            // original DB so we do not depend on name-based lookup here.
            // See monsters_translation.csv: Monster_Shinsu;10;Shinsu;...
            monster_index: 10,
            monster_name: "Shinsu",
            max_count_per_owner: 1,
            life_time_ms: 0,
            follow_distance: 3,
            leash_distance: 16,
            // Shinsu's effective attack pattern fits within a 2-tile Chebyshev
            // radius; the detailed shape is enforced in pet_runtime.
            attack_range: 2,
            primary_skill: PetSkillId::ShinsuClaw,
            persistent: false,
        },
    );

    // Taoist Skeleton pet, mirrors C# Settings.SkeletonName = "BoneFamiliar".
    // monsters_translation.csv: Monster_BoneFamiliar;9;BoneFamiliar;...
    map.insert(
        PetKind::TaoistSkeleton,
        PetTemplate {
            kind: PetKind::TaoistSkeleton,
            monster_index: 9,
            monster_name: "BoneFamiliar",
            // 同类重复施法只召回已有召唤物。
            max_count_per_owner: 1,
            life_time_ms: 0,
            follow_distance: 3,
            leash_distance: 16,
            // Skeleton/BoneFamiliar is a true 1-tile melee pet.
            attack_range: 1,
            primary_skill: PetSkillId::SkeletonMelee,
            persistent: false,
        },
    );

    map.insert(
        PetKind::WizardTamed,
        PetTemplate {
            kind: PetKind::WizardTamed,
            monster_index: 9,
            monster_name: "BoneFamiliar",
            max_count_per_owner: 5,
            life_time_ms: 0,
            follow_distance: 3,
            leash_distance: 16,
            attack_range: 1,
            primary_skill: PetSkillId::SkeletonMelee,
            persistent: false,
        },
    );

    map
});

pub fn pet_template(kind: PetKind) -> Option<&'static PetTemplate> {
    PET_TEMPLATES.get(&kind)
}
