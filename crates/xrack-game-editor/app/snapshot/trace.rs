//! Optional offline diagnostics. The simulation is read only after a committed
//! step. IDs refer to scene placements, never to transient ECS slot numbers.
use super::studio;
use serde_json::{Value, json};
use std::io::{self, Write};
use xrack_game::{
    GameSession,
    activity::{InputActions, TimerElapsed},
    animation::{Animator, MotionPlayback, MotionResult, MotionTransition, Player},
    atlas::{Flipbook, SpriteMarker},
    audio::{SoundFinished, SoundSource},
    combat::{SkillActivation, Vitals},
    graph::MotionGraph,
    groups::{GroupMessage, Groups},
    map::Placement,
    navigation::{GroundTarget, SlideCollision, TopDownController},
    physics::{
        AreaEvent2D, AreaEvent3D, AreaPhase, CharacterEvent, CharacterHit, CharacterMotor,
        CollisionObject, JumpKind, RayChanged2D, RayChanged3D,
    },
    platform::{PlatformController2D, PlatformEvent},
};

fn jump(kind: JumpKind) -> &'static str {
    match kind {
        JumpKind::Ground => "ground",
        JumpKind::Wall => "wall",
        JumpKind::Air => "air",
    }
}
fn phase(phase: AreaPhase) -> &'static str {
    match phase {
        AreaPhase::Exited => "exited",
        AreaPhase::Entered => "entered",
        AreaPhase::Crossed => "crossed",
    }
}
fn object(value: CollisionObject) -> Value {
    json!({"id":value.id,"area":value.area})
}

fn events(session: &studio::play::Session) -> Vec<Value> {
    let w = &session.runtime.app.world;
    let id = |e| w.get::<Placement>(e).map(|p| p.id);
    let mut events = Vec::new();
    let mut area = |actor, target, op, dimension: u8| {
        events.push(json!({"event":"area","dimension":dimension,"actor":id(actor),"target":object(target),"phase":phase(op)}));
    };
    for e in w.current_events::<AreaEvent2D>() {
        area(e.observer, e.target, e.phase, 2);
    }
    for e in w.current_events::<AreaEvent3D>() {
        area(e.observer, e.target, e.phase, 3);
    }
    let mut ray = |actor,
                   previous: Option<CollisionObject>,
                   current: Option<CollisionObject>,
                   dimension: u8| {
        events.push(
            json!({"event":"ray","dimension":dimension,"actor":id(actor),
            "previous":previous.map(object),"current":current.map(object)}),
        );
    };
    for e in w.current_events::<RayChanged2D>() {
        ray(e.observer, e.previous, e.current, 2);
    }
    for e in w.current_events::<RayChanged3D>() {
        ray(e.observer, e.previous, e.current, 3);
    }
    for e in w.current_events::<SlideCollision>() {
        let target = match e.hit.target {
            GroundTarget::Boundary => json!({"boundary":true}),
            GroundTarget::Tile(cell) => json!({"cell":cell}),
            GroundTarget::Object(o) => object(o),
        };
        events.push(json!({"event":"slide","actor":id(e.actor),"target":target,"normal":e.hit.contact.normal,"fraction":e.hit.contact.fraction}));
    }
    for &event in w.current_events::<PlatformEvent>() {
        use PlatformEvent::*;
        events.push(match event {
            Jumped{actor,kind,side,remaining}=>json!({"event":"jump","dimension":2,"actor":id(actor),"kind":jump(kind),"side":side,"remaining":remaining}),
            Landed{actor,cell,platform}=>json!({"event":"land","dimension":2,"actor":id(actor),"cell":cell,"platform":platform}),
            Dropped(e)=>json!({"event":"drop","actor":id(e)}),
            Climbing{actor,active}=>json!({"event":"climb","actor":id(actor),"active":active}),
            Respawned(e)=>json!({"event":"respawn","actor":id(e)}),
            Arrived(e)=>json!({"event":"arrive","actor":id(e)}),
            Blocked(e)=>json!({"event":"blocked","actor":id(e)}),
        });
    }
    for &event in w.current_events::<CharacterEvent>() {
        use CharacterEvent::*;
        events.push(match event {
            Floor{actor,grounded,support}=>json!({"event":"floor","actor":id(actor),"grounded":grounded,"support":support}),
            Landed{actor,support,speed}=>json!({"event":"land","dimension":3,"actor":id(actor),"support":support,"speed":speed}),
            Jumped{actor,kind,count}=>json!({"event":"jump","dimension":3,"actor":id(actor),"kind":jump(kind),"count":count}),
            Ceiling{actor}=>json!({"event":"ceiling","actor":id(actor)}),
            WallSlide{actor,sliding,normal}=>json!({"event":"wall","actor":id(actor),"sliding":sliding,"normal":normal}),
        });
    }
    for e in w.current_events::<CharacterHit>() {
        events.push(json!({"event":"contact","actor":id(e.actor),"target":e.id,"normal":e.normal,"point":e.point,"impulse":e.impulse}));
    }
    for e in w.current_events::<MotionTransition>() {
        events.push(
            json!({"event":"motion-entry","actor":id(e.entity),"from":e.from,"to":e.to,
            "cause":e.cause,"guard":e.guard,"blend":e.blend,"elapsed":e.elapsed}),
        );
    }
    for &event in w.current_events::<MotionResult>() {
        events.push(match event {
            MotionResult::Arrived{entity,target,teleported}=>json!({"event":"motion-arrived","actor":id(entity),"target":target,"teleported":teleported}),
            MotionResult::Rejected{entity,target}=>json!({"event":"motion-rejected","actor":id(entity),"target":target}),
        });
    }
    for event in w.current_events::<TimerElapsed>() {
        events.push(json!({"event":"timer-elapsed","actor":id(event.actor),"count":event.count,"total":event.total}));
    }
    for event in w.current_events::<GroupMessage>() {
        events.push(json!({"event":"group-message","actor":id(event.recipient),"sender":id(event.sender),"group":event.group,"value":event.value}));
    }
    for e in w.current_events::<SkillActivation>() {
        events.push(json!({"event":"cast","actor":id(e.source),"target":id(e.target)}));
    }
    for e in w.current_events::<SpriteMarker>() {
        events.push(json!({"event":"marker","actor":id(e.actor),"clip":e.clip,"frame":e.frame,"name":e.name,"count":e.count}));
    }
    for e in w.current_events::<SoundFinished>() {
        events.push(json!({"event":"sound-finished","actor":id(e.actor)}));
    }
    events
}

fn actors(session: &studio::play::Session, tick: u32) -> Vec<Value> {
    let w = &session.runtime.app.world;
    let tape = session.recorded_actions();
    let mut actors = Vec::new();
    let mut ids: std::collections::BTreeSet<_> = session.control_actors().into_iter().collect();
    ids.extend(
        w.query::<Groups>()
            .filter_map(|(e, _)| w.get::<Placement>(e).map(|p| p.id)),
    );
    ids.extend(
        w.query::<MotionPlayback>()
            .filter_map(|(e, _)| w.get::<Placement>(e).map(|p| p.id)),
    );
    for id in ids {
        let Some(e) = session.entity(id) else {
            continue;
        };

        let mut actor = json!({"id":id, "position":session.position(id)});
        // At end of playback the live controls have already been released.
        if let Some(c) = tape.as_ref().and_then(|t| t.input(id))
            && let Some(f) = c.frame_at(tick)
        {
            let names = |mask: i64| {
                c.names()
                    .iter()
                    .enumerate()
                    .filter_map(|(i, name)| (mask & (1i64 << i) != 0).then_some(name.as_str()))
                    .collect::<Vec<_>>()
            };
            actor["input"] = json!({
                "held":names(f.held), "pressed":names(f.pressed), "released":names(f.released),
                "movement":[f.movement.x,f.movement.z], "look":[f.look.x,f.look.y]
            });
        } else if let Some(table) = w.get::<InputActions>(e) {
            let f = table.frame();
            actor["input"] =
                json!({"movement":[f.movement.x,f.movement.z], "look":[f.look.x,f.look.y]});
        }
        if let Some(g) = w.get::<Groups>(e) {
            actor["groups"] =
                json!({"memberships":g.names().collect::<Vec<_>>(),"pending":g.pending()});
        }
        if let Some(p) = w.get::<Player>(e)
            && let Some(a) = w.get::<Animator>(e)
        {
            let sample = p.sample_graph(a, w.get::<MotionGraph>(e), session.clock().delta);
            let playback = w.get::<MotionPlayback>(e);
            actor["motion"] = json!({"state":p.node,"ticks":p.ticks,"source":sample.source,"target":sample.target,
                "blend":sample.blend,"goal":playback.map(|m|m.target),"mode":playback.map(|m|m.mode)});
        }
        if let Some(sprite) = w.get::<Flipbook>(e) {
            actor["sprite"] =
                json!({"clip":sprite.active, "frame":sprite.frame(), "playing":sprite.playing});
        }
        if let Some(source) = w.get::<SoundSource>(e) {
            actor["sound"] = json!({"frame":source.cursor, "playing":source.playing});
        }
        if let Some(controller) = w.get::<TopDownController>(e) {
            let [x, z] = controller.motion.velocity;
            actor["top_down"] =
                json!({"velocity":[x,0.,z], "contacts":controller.motion.collisions});
        }
        if let Some(m) = w.get::<CharacterMotor>(e).and_then(|m| m.status) {
            actor["character"] = json!({
                "grounded":m.state.grounded, "velocity":m.velocity, "support":m.support_id,
                "wall":m.state.hit_wall, "jumps":m.state.jumps
            });
        }
        if let Some(platform) = w.get::<PlatformController2D>(e)
            && let Some(s) = &platform.state
        {
            actor["platform"] = json!({
                "grounded":s.grounded, "velocity":platform.velocity(), "floor":s.floor,
                "support":s.motion.supporting_platform, "ladder":s.motion.climbing_ladder,
                "jumps":s.motion.jump_count, "remaining":platform.air_left()
            });
        }
        if let Some(stats) = w.get::<Vitals>(e) {
            actor["vitals"] =
                json!({"health":stats.health, "mana":stats.mana, "cooldown":stats.cooldown});
        }
        actors.push(actor);
    }
    actors
}

pub(super) fn sample(out: &mut impl Write, session: &studio::play::Session) -> io::Result<()> {
    let tick = u32::try_from(session.clock().tick).map_err(io::Error::other)?;
    let mut row = json!({"tick":tick,"actors":actors(session,tick),"events":events(session)});
    let pcm = session.audio_frames();
    if !pcm.is_empty() {
        row["peak"] = json!(pcm.as_flattened().iter().fold(0f32, |v, x| v.max(x.abs())));
    }
    serde_json::to_writer(&mut *out, &row)?;
    out.write_all(b"\n")
}
