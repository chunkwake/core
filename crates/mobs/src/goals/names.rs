//! Имена целей для плагинов: ключи `VanillaGoal` Paper без `minecraft:`.

use super::*;

/// Ключ цели у этого вида (`MobGoalHelper.getKey`): часть видов регистрирует
/// свой подкласс цели, и Paper называет его отдельно.
pub fn key(goal: &Goal, species: Species) -> &'static str {
    use Species as S;
    let spider = matches!(species, S::Spider | S::CaveSpider);
    match goal {
        Goal::Aqua(a) => match a {
            Aqua::School { .. } => "schoolable_fish_follow_flock_leader",
            Aqua::SwimWithPlayer { .. } => "dolphin_swim_with_player",
            Aqua::Escort { .. } => "follow_player_ridden_entity",
            Aqua::Jump { .. } => "dolphin_jump",
            Aqua::BreathAir => "breath_air",
            Aqua::Treasure { .. } => "dolphin_swim_to_treasure",
        },
        Goal::Errand(e) => e.key(),
        Goal::Fox(f) => f.key(),
        Goal::Panda(p) => p.key(),
        Goal::Visit(v) => v.key(),
        Goal::Bee(b) => b.key(),
        Goal::OfferFlower { .. } => "offer_flower",
        Goal::Breeze(_) => "breeze",
        Goal::Roam(_) => "roam",
        Goal::Muse(_) => "muse",
        Goal::Retreat => "retreat",
        Goal::Shun { .. } => "shun",
        Goal::Covet(_) => "covet",
        Goal::PiglinLife(_) => "piglin_life",
        Goal::Spell(s) => s.key(),
        Goal::Lob(_) => "ranged_attack",
        Goal::HeadHome { .. } => "move_towards_restriction",
        Goal::PushDoor { .. } => "raider_open_door",
        Goal::Spear(_) => "spear_use",
        Goal::Lance(_) => "spear_attack",
        Goal::Float => match species {
            S::Fox => "fox_float",
            S::HappyGhast => "happy_ghast_float",
            _ => "float",
        },
        Goal::Spellcast if species == S::Evoker => "evoker_casting_spell",
        Goal::Spellcast => "spellcaster_casting_spell",
        Goal::Panic { .. } => match species {
            S::Wolf | S::Cat | S::Parrot => "tamable_animal_panic",
            S::Rabbit => "rabbit_panic",
            S::Fox => "fox_panic",
            S::Panda => "panda_panic",
            S::Turtle => "turtle_panic",
            S::Horse | S::Donkey | S::Mule | S::SkeletonHorse | S::ZombieHorse => {
                "horse_mount_panic"
            }
            _ => "panic",
        },
        Goal::Breed { .. } => match species {
            S::Fox => "fox_breed",
            S::Panda => "panda_breed",
            S::Turtle => "turtle_breed",
            _ => "breed",
        },
        Goal::Tempt { .. } => match species {
            S::Cat => "cat_tempt",
            S::Ocelot => "ocelot_tempt",
            _ => "tempt",
        },
        Goal::FollowParent { .. } if species == S::Fox => "fox_follow_parent",
        Goal::FollowParent { .. } => "follow_parent",
        Goal::FollowOwner { .. } => "follow_owner",
        Goal::Stroll {
            avoid_water, swim, ..
        } => match species {
            S::Cod | S::Salmon | S::TropicalFish | S::Pufferfish => "fish_swim",
            S::Turtle => "turtle_random_stroll",
            _ if *swim => "random_swimming",
            _ if *avoid_water => "water_avoiding_random_stroll",
            _ => "random_stroll",
        },
        Goal::MoveTowardsTarget { .. } => "move_towards",
        Goal::RunCrazy { .. } => "horse_run_around_like_crazy",
        Goal::MoveBackToVillage { .. } => "move_back_to_village",
        Goal::GolemStroll { .. } => "golem_random_stroll_in_village",
        Goal::DefendVillage { .. } => "iron_golem_defend_village",
        Goal::ResetAnger { .. } => "reset_universal_anger",
        Goal::SilverfishMerge { .. } => "silverfish_merge_with_stone",
        Goal::LookAtPlayer { .. } => match species {
            S::Fox => "fox_look_at_player",
            S::Panda => "panda_look_at_player",
            _ => "look_at_player",
        },
        Goal::LookAround { .. } => "random_look_around",
        Goal::EatBlock { .. } => "eat_block",
        Goal::RandomStand { .. } => "horse_random_stand",
        Goal::FoxEatBerries { .. } => "fox_eat_berries",
        Goal::FoxSearchForItems { .. } => "fox_search_for_items",
        Goal::RabbitRaidGarden { .. } => "rabbit_raid_garden",
        Goal::BreakDoor(_) if species == S::Vindicator => "vindicator_break_door",
        Goal::BreakDoor(_) => "break_door",
        Goal::Melee(m) => match species {
            S::Drowned => "drowned_attack",
            S::Frostbite => "ranged_zombie_melee_attack",
            S::Fox => "fox_melee_attack",
            S::PolarBear => "polar_bear_melee_attack",
            S::Panda => "panda_attack",
            S::Bee => "bee_attack",
            S::Skeleton | S::Stray | S::Bogged | S::Parched | S::WitherSkeleton => "skeleton_melee",
            _ if spider => "spider_attack",
            _ if m.zombie => "zombie_attack",
            _ => "melee_attack",
        },
        Goal::HurtBy { .. } => match species {
            S::Llama | S::TraderLlama => "llama_hurt_by",
            S::Panda => "panda_hurt_by",
            S::PolarBear => "polar_bear_hurt_by",
            S::Bee => "bee_hurt_by_other",
            _ => "hurt_by",
        },
        Goal::NearestPlayer { .. }
        | Goal::NearestPrey { .. }
        | Goal::NearestOfKind { .. }
        | Goal::AngryPlayer { .. } => match species {
            _ if spider => "spider",
            S::Shulker => "shulker_nearest_attack",
            S::Bee => "bee_become_angry",
            S::Cat => "non_tame_random",
            _ => "nearest_attackable",
        },
        Goal::EndermanLook { .. } => "enderman_look_for_player",
        Goal::EndermanFreeze => "enderman_freeze_when_looked_at",
        Goal::EndermanHands { leave: true } => "enderman_leave_block",
        Goal::EndermanHands { leave: false } => "enderman_take_block",
        Goal::HuntHoglin { .. } => "nearest_attackable",
        Goal::DefendTrusted { dealt: true, .. } => "owner_hurt_target",
        Goal::DefendTrusted { .. } => "fox_defend_trusted",
        Goal::TraderDefend { .. } => "trader_llama_defend_wandering_trader",
        Goal::Swell { .. } => "creeper_swell",
        Goal::RangedBow(_) => "ranged_bow_attack",
        Goal::RangedCrossbow(_) => "ranged_crossbow_attack",
        Goal::LlamaSpit { .. } | Goal::WitherSkulls { .. } => "ranged_attack",
        Goal::ZombieThrow { .. } => "ranged_zombie_ranged_attack",
        Goal::DrownedToWater { .. } => "drowned_go_to_water",
        Goal::DrownedTrident { .. } => "drowned_trident_attack",
        Goal::DrownedToBeach { .. } => "drowned_go_to_beach",
        Goal::DrownedSwimUp { .. } => "drowned_swim_up",
        Goal::WitherCharge => "wither_do_nothing",
        Goal::FlyingStroll { .. } if species == S::Parrot => "parrot_wander",
        Goal::FlyingStroll { .. } => "water_avoiding_random_flying",
        Goal::LlamaCaravan { .. } => "llama_follow_caravan",
        Goal::CatRelax => "cat_relax_on_owner",
        Goal::CatSitOnBlock => "cat_sit_on_block",
        Goal::CatLieOnBlock => "cat_lie_on_block",
        Goal::HoldGround { .. } => "illager_hold_ground_attack",
        Goal::Patrol { .. } => "raider_long_distance_patrol",
        Goal::ObtainBanner { .. } => "raider_obtain_raid_leader_banner",
        Goal::RaidPathfind { .. } => "raider_pathfind_to_raid",
        Goal::RaidMoveVillage { .. } => "raider_move_through_village",
        Goal::RaidCelebration => "raider_celebration",
        Goal::RestrictSun => "restrict_sun",
        Goal::FleeSun { .. } => "flee_sun",
        Goal::AvoidPlayer { .. } | Goal::AvoidKin { .. } => match species {
            S::Cat => "cat_avoid_entity",
            S::Ocelot => "ocelot_avoid_entity",
            S::Rabbit => "rabbit_avoid_entity",
            S::Wolf => "wolf_avoid_entity",
            S::Panda => "panda_avoid",
            _ => "avoid_entity",
        },
        Goal::OcelotAttack { .. } => "ocelot_attack",
        Goal::StriderLava { .. } => "strider_go_to_lava",
        Goal::PandaSneeze => "panda_sneeze",
        Goal::TurtleLayEgg { .. } => "turtle_lay_egg",
        Goal::TurtleGoWater { .. } => "turtle_go_to_water",
        Goal::TurtleGoHome { .. } => "turtle_go_home",
        Goal::TurtleTravel { .. } => "turtle_travel",
        Goal::Leap { .. } => "leap_at",
        Goal::CubeFloat => "cube_mob_float",
        Goal::CubeAttack { .. } => "cube_mob_attack",
        Goal::CubeRandomDir { .. } => "cube_mob_random_direction",
        Goal::CubeKeepJumping => "cube_mob_keep_on_jumping",
        Goal::SulfurTempt { .. } => "sulfur_cube_tempt",
        Goal::SulfurSearch { .. } => "sulfur_cube_search_for_items",
        Goal::PhantomAttackStrategy { .. } => "phantom_attack_strategy",
        Goal::PhantomSweepAttack { .. } => "phantom_sweep_attack",
        Goal::PhantomCircleAroundAnchor { .. } => "phantom_circle_around_anchor",
        Goal::PhantomTarget { .. } => "phantom_attack_player",
        Goal::FloatAround { .. } => "random_float_around",
        Goal::GhastTempt { .. } => "tempt_for_non_pathfinders",
        // Поведение `Brain`: у таких мобов в ванили целей нет.
        Goal::GoatRam { .. }
        | Goal::LongJump(_)
        | Goal::Croak { .. }
        | Goal::Shore(_)
        | Goal::AllayPickup { .. }
        | Goal::AllayDeliver { .. }
        | Goal::AllayFollow { .. }
        | Goal::FrogTongue { .. }
        | Goal::SnifferDig { .. } => "behaviour",
    }
}

/// Моб живёт на `Brain`: `goalSelector` в ванили пуст.
pub fn brained(species: Species) -> bool {
    use Species as S;
    matches!(
        species,
        S::Allay
            | S::Armadillo
            | S::Axolotl
            | S::Breeze
            | S::Camel
            | S::CamelHusk
            | S::CopperGolem
            | S::Creaking
            | S::Frog
            | S::Goat
            | S::Hoglin
            | S::Zoglin
            | S::Piglin
            | S::PiglinBrute
            | S::Sniffer
            | S::Tadpole
            | S::Warden
            | S::Nautilus
            | S::ZombieNautilus
    )
}
