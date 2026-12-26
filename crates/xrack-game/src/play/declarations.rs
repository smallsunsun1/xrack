//! Component dependencies, checkpoint lifetime and gameplay observations.
//! Preserve observer order for version 3 action tapes.
use super::*;
use crate::components::{Declaration, authored, state};
use crate::physics::{Area3D, Collider2D, CollisionLayers, RayCast3D};
use crate::platform::{MovingPlatform2D, PlatformController2D};

pub(super) fn builtins() -> Vec<Declaration> {
    let mut plan = crate::components::standard();
    plan.extend([
        authored::<crate::navigation::traversal::TraversalMap>("TraversalMap")
            .check(|map| map.validate())
            .observe(|map, add| {
                for l in &map.links {
                    add(l.enabled.into());
                }
            })
            .build(),
        authored::<crate::navigation::traversal::TraversalAgent>("TraversalAgent")
            .observe(|agent, add| {
                for v in [
                    agent.landing,
                    agent.goal,
                    agent.crossing,
                    agent.elapsed,
                    agent.replans,
                ] {
                    add(v.into());
                }
                add(agent.blocked.into());
            })
            .build(),
        authored::<Appearance>("Appearance")
            .observe(observation::appearance)
            .build(),
        state::<Vitals>("studio.vitals", &["Attributes"])
            .initialize_from::<Attributes>(|stats| Vitals::full(*stats))
            .observe(observation::vitals)
            .build(),
        state::<Swing>(
            "studio.swing",
            &[
                "AttackSet",
                "Skill",
                "SkillSet",
                "CastTiming",
                "Attributes",
                "Brain",
            ],
        )
        .observe(observation::swing)
        .build(),
        state::<Stagger>("studio.stagger", &["Attributes"])
            .observe(observation::stagger)
            .build(),
        state::<SlotTimers>("studio.slot-timers", &["SkillSet", "Attributes"])
            .observe(observation::slot_timers)
            .build(),
        state::<Engagement>("studio.engagement", &["Perception", "Brain", "Faction"])
            .observe(observation::engagement)
            .build(),
        authored::<CharacterMotor>("CharacterMotor")
            .observe(observation::character_motor)
            .build(),
        state::<Player>(
            "studio.player",
            &[
                "AttackSet",
                "SkillSet",
                "Animator",
                "MotionGraph",
                "StateBlends",
            ],
        )
        .initialize_from::<Animator>(|_| Player::default())
        .observe(observation::player)
        .build(),
        authored::<Flipbook>("Flipbook")
            .observe(observation::flipbook)
            .build(),
        authored::<PlatformController2D>("PlatformController2D")
            .observe(observation::platform_controller2d)
            .build(),
        state::<Decision>(
            "studio.decision",
            &[
                "AttackSet",
                "Brain",
                "SkillSet",
                "Perception",
                "DecisionGraph",
                "Skill",
                "SkillLink",
            ],
        )
        .observe(observation::decision)
        .build(),
        state::<crate::brain::PendingCast>(
            "studio.windup",
            &[
                "AttackSet",
                "Skill",
                "SkillSet",
                "Perception",
                "CastTiming",
                "SkillLink",
                "Attributes",
            ],
        )
        .observe(observation::pending_cast)
        .build(),
        state::<Flights>("studio.flights", &["Attributes"])
            .retain_when(|c| {
                c.previous.has::<SkillSet>(c.actor)
                    || c.unchanged("SkillSet") && c.unchanged("Skill") && c.unchanged("Delivery")
            })
            .observe(observation::flights)
            .build(),
        state::<Afflictions>("studio.afflictions", &["Attributes"])
            .observe(observation::afflictions)
            .build(),
        authored::<Inventory>("Inventory")
            .check(|c| {
                c.validate()
                    .map_err(|_| invalid("Invalid inventory, item stack or equipment slot"))
            })
            .observe(observation::inventory)
            .build(),
        authored::<crate::objectives::QuestLog>("QuestLog")
            .check(|c| {
                if c.valid() {
                    Ok(())
                } else {
                    Err(invalid("Invalid quest progress or reward"))
                }
            })
            .observe(observation::quest_log)
            .build(),
        authored::<crate::audio::SoundSource>("SoundSource").build(),
        authored::<crate::audio::SoundListener>("SoundListener").build(),
        authored::<crate::audio::AudioMix>("AudioMix").build(),
        authored::<crate::view::CameraTarget2D>("CameraTarget2D").build(),
        authored::<crate::physics::PhysicsSpace>("PhysicsSpace")
            .observe(|space, add| {
                add(u64::from(space.owner.id().unwrap_or(0)));
                add(space.gravity_percent as u64);
            })
            .build(),
        authored::<TimeDomain>("TimeDomain")
            .check(|domain| {
                if domain.percent <= 400 {
                    Ok(())
                } else {
                    Err(invalid("Clock rate exceeds 400 percent"))
                }
            })
            .observe(|domain, add| {
                add(domain.mode as u64);
                add(domain.paused.into());
                add(domain.percent.into());
            })
            .build(),
        authored::<ActorTimer>("ActorTimer").build(),
        authored::<TopDownController>("TopDownController")
            .requires(&["InputActions"])
            .build(),
        authored::<crate::activity::CharacterController3D>("CharacterController3D")
            .requires(&["InputActions", "CharacterMotor"])
            .build(),
        authored::<Sequence>("Sequence").build(),
        authored::<Junction>("Junction").build(),
        authored::<Traveler>("Traveler").build(),
        authored::<crate::motion::RootMotion>("RootMotion")
            .requires(&["CharacterMotor", "Animator"])
            .build(),
        authored::<crate::motion::MotionMatching>("MotionMatching")
            .requires(&["Animator"])
            .build(),
        authored::<crate::physics::FollowCamera>("FollowCamera").build(),
        authored::<crate::effects::Feedback>("Feedback").build(),
        authored::<crate::effects::CueTrack>("CueTrack")
            .requires(&["Animator", "Feedback"])
            .build(),
        authored::<Vehicle>("Vehicle").build(),
        authored::<crate::physics::Cabin>("Cabin")
            .requires(&["Vehicle"])
            .build(),
        authored::<Motion>(NAME).build(),
        authored::<crate::scene::SceneTransform>(crate::scene::TRANSFORM).build(),
        authored::<SceneLight>("SceneLight").build(),
        authored::<Collider>("Collider").version(2).build(),
        authored::<crate::effects::ParticleEffect>("ParticleEffect").build(),
        authored::<JointLink>("JointLink")
            .requires(&["Collider"])
            .build(),
        authored::<Patrol>("Patrol").build(),
        authored::<Visual>("Visual").build(),
        authored::<Behavior>("Behavior")
            .requires(&["Motion"])
            .build(),
        authored::<crate::campaign::catalog::EnemyResource>(crate::campaign::catalog::BINDING)
            .build(),
        authored::<Attributes>("Attributes").build(),
        authored::<LootTable>("LootTable")
            .check(|c| c.validate().map_err(|_| invalid("Invalid loot table")))
            .requires(&["Attributes"])
            .build(),
        authored::<crate::rules::Tags>("Tags")
            .check(|c| {
                if c.validate() {
                    Ok(())
                } else {
                    Err(invalid(
                        "Invalid status, ability policy or attribute modifier",
                    ))
                }
            })
            .retains_if_unchanged(&["Attributes"])
            .build(),
        authored::<crate::rules::AbilityPolicy>("AbilityPolicy")
            .check(|c| {
                if c.valid() {
                    Ok(())
                } else {
                    Err(invalid(
                        "Invalid status, ability policy or attribute modifier",
                    ))
                }
            })
            .requires(&["Skill"])
            .build(),
        authored::<crate::combat::Modifiers>("Modifiers")
            .check(|c| {
                if c.valid() {
                    Ok(())
                } else {
                    Err(invalid(
                        "Invalid status, ability policy or attribute modifier",
                    ))
                }
            })
            .build(),
        authored::<Skill>("Skill").requires(&["Attributes"]).build(),
        authored::<Delivery>("Delivery")
            .check(|c| {
                if c.valid() {
                    Ok(())
                } else {
                    Err(invalid("Invalid skill delivery"))
                }
            })
            .requires(&["Skill"])
            .build(),
        authored::<SkillSet>("SkillSet")
            .check(|c| {
                if c.valid() {
                    Ok(())
                } else {
                    Err(invalid("Invalid, duplicate or excessive skill slots"))
                }
            })
            .requires(&["AbilityControl"])
            .build(),
        authored::<AbilityControl>("AbilityControl")
            .requires(&["Skill"])
            .retains_if_unchanged(&[
                "AttackSet",
                "Brain",
                "SkillSet",
                "Perception",
                "DecisionGraph",
                "Skill",
                "SkillLink",
            ])
            .build(),
        authored::<Faction>("Faction").build(),
        authored::<Perception>("Perception")
            .check(|c| {
                if c.valid() {
                    Ok(())
                } else {
                    Err(invalid(
                        "Perception requires a positive sight radius within its home leash",
                    ))
                }
            })
            .requires(&["Brain"])
            .build(),
        authored::<AttackSet>("AttackSet")
            .requires(&["SkillSet"])
            .build(),
        authored::<HurtSphere>("HurtSphere")
            .requires(&["Attributes"])
            .build(),
        authored::<crate::brain::CastTiming>("CastTiming")
            .requires(&["Skill"])
            .build(),
        authored::<crate::combat::SkillLink>("SkillLink")
            .requires(&["Skill"])
            .build(),
        authored::<crate::brain::Blackboard>("Blackboard")
            .requires(&["Brain"])
            .build(),
        authored::<Brain>("Brain").requires(&["Skill"]).build(),
        authored::<crate::motion::ControlRig>("ControlRig")
            .requires(&["Animator"])
            .build(),
        authored::<Pursuit>("Pursuit").requires(&["Brain"]).build(),
        authored::<crate::graph::DecisionGraph>("DecisionGraph")
            .requires(&["Brain"])
            .build(),
        authored::<crate::graph::MaterialInstance>("MaterialInstance").build(),
        authored::<crate::graph::MaterialGraph>("MaterialGraph").build(),
        authored::<crate::graph::MotionGraph>("MotionGraph")
            .requires(&["Animator"])
            .build(),
        authored::<crate::combat::EffectChain>("EffectChain")
            .requires(&["Skill"])
            .build(),
        authored::<crate::combat::StatSheet>("StatSheet").build(),
        authored::<crate::animation::StateBlends>("StateBlends")
            .requires(&["MotionGraph"])
            .build(),
        authored::<crate::graph::motion::MotionSource>("MotionSource")
            .requires(&["MotionGraph"])
            .build(),
        authored::<Area3D>("Area3D").build(),
        authored::<RayCast3D>("RayCast3D").build(),
        authored::<Collider2D>("Collider2D").build(),
        authored::<crate::physics::RigidBody2D>("RigidBody2D")
            .requires(&["Collider2D"])
            .build(),
        authored::<crate::physics::Joint2D>("Joint2D")
            .requires(&["RigidBody2D"])
            .build(),
        authored::<CollisionLayers>("CollisionLayers").build(),
        authored::<MovingPlatform2D>("MovingPlatform2D").build(),
        authored::<crate::groups::Groups>("Groups").build(),
        authored::<crate::animation::MotionPlayback>("MotionPlayback")
            .requires(&["MotionGraph"])
            .retain_when(|c| c.present("MotionGraph"))
            .build(),
        state::<crate::physics::Rider>("studio.rider", &["CharacterMotor"]).build(),
        state::<SquadGoal>(
            "studio.squad",
            &[
                "Collider",
                "Collider2D",
                "TopDownController",
                "CharacterMotor",
                "PlatformController2D",
                "CollisionLayers",
                "Motion",
                "Patrol",
                "Brain",
                "Behavior",
            ],
        )
        .retain_when(|c| c.same_ground)
        .build(),
        state::<Spawned>("studio.spawned", &[])
            .retain_when(|_| false)
            .build(),
        state::<crate::motion::MotionCursor>(
            "studio.motion-cursor",
            &["MotionMatching", "Animator", "MotionGraph"],
        )
        .build(),
        state::<Corridor>("studio.corridor", &["Brain", "Pursuit", "Perception"])
            .retain_when(|c| c.same_ground)
            .build(),
        state::<CastOrder>(
            "studio.cast",
            &[
                "AttackSet",
                "Brain",
                "SkillSet",
                "Perception",
                "DecisionGraph",
                "Skill",
                "SkillLink",
            ],
        )
        .build(),
        state::<Cursor>("studio.cursor", &["Patrol"]).build(),
        state::<Destination>(
            "studio.destination",
            &[
                "Collider",
                "Collider2D",
                "TopDownController",
                "CharacterMotor",
                "PlatformController2D",
                "CollisionLayers",
                "Motion",
                "Patrol",
                "Brain",
                "Behavior",
            ],
        )
        .retain_when(|c| c.same_ground)
        .build(),
        authored::<sync::NetworkSync>("NetworkSync").build(),
        authored::<TreeSpawner>("TreeSpawner").build(),
        state::<roster::Ownership>("studio.tree-owner", &[])
            .retain_when(|_| false)
            .build(),
    ]);
    plan
}
