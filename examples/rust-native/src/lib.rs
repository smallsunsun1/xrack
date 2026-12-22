//! Phase Lock. One Rust game state drives the timing strip and a stack of 3D plates.
use std::rc::Rc;
use xrack::scene3d::{GameWorld3D, Prefab3D};
use xrack::ui::*;

const INK: Color = Color(0x101422ff);
const MINT: Color = Color(0x67ffd2ff);
const WHITE: Color = Color(0xf5f7ffff);
const DIM: Color = Color(0x9ca9c5ff);
const LEVELS: usize = 4;

struct Game {
    plates: GameWorld3D<bool>,
    level: usize,
    phase: f64,
    missed: bool,
}

impl Default for Game {
    fn default() -> Self {
        let mut plates = GameWorld3D::default();
        let plate = Rc::new(Prefab3D::new(false));
        for _ in 0..LEVELS {
            plates.spawn(plate.clone());
        }
        Self {
            plates,
            level: 0,
            phase: -1.2,
            missed: false,
        }
    }
}

impl Game {
    fn finished(&self) -> bool {
        self.level == LEVELS
    }
    fn offset(&self) -> f64 {
        self.phase.sin()
    }
    fn step(&mut self, dt: f64) {
        self.phase += dt * (1.7 + self.level as f64 * 0.42);
    }
    fn tap(&mut self) {
        if self.finished() {
            *self = Self::default();
            return;
        }
        self.missed = self.offset().abs() > 0.20;
        if self.missed {
            return;
        }
        let next = self.plates.iter().nth(self.level).map(|(id, _)| id);
        if let Some(plate) = next.and_then(|id| self.plates.get_mut(id)) {
            *plate.edit() = true;
            self.level += 1;
            self.phase = -1.2;
        }
    }

    fn tower(&self) -> SceneView3D {
        let layers = self.plates.iter().enumerate().map(|(i, (_, plate))| {
            let (angle, tint) = if *plate.component() {
                (0., MINT)
            } else if i == self.level {
                (self.offset() * 42., Color(0xffbd72ff))
            } else {
                (18. + i as f64 * 9., Color(0x7474f6ff))
            };
            Node3D::new()
                .id(format!("plate-{i}"))
                .position(Point3D::new(0., (i as f64 - 1.5) * 0.58, 0.))
                .orientation(Quaternion3D::from_axis_angle(
                    Vector3D::new(0., 1., 0.),
                    angle,
                ))
                .child(
                    Model3D::new()
                        .id(format!("tile-{i}"))
                        .pickable(true)
                        .mesh("primitive:box")
                        .scale(Vector3D::new(2.35, 0.39, 2.35))
                        .color(tint),
                )
        });
        SceneView3D::new()
            .id("tower")
            .width(px(416))
            .height(px(448))
            .camera_distance(6.4)
            .camera_pitch(26.)
            .camera_yaw(38.)
            .ambient_intensity(0.55)
            .scene_background(INK)
            .fxaa(true)
            .children(layers)
    }

    fn controls(state: &State<Game>, finished: &Selection<bool>) -> Rectangle {
        let level = state.select(|g| g.level);
        let position = state.select(|g| if g.finished() { 0. } else { g.offset() });
        let cue = state.select(|g| {
            if g.finished() {
                "Stack aligned. Play again?"
            } else if g.missed {
                "Missed it. Try the next pass."
            } else {
                "Tap inside the mint strip."
            }
        });
        let cursor = Rectangle::new()
            .id("cursor")
            .x(position.map(|x| px(137. + 140. * x)))
            .y(px(-8))
            .width(px(6))
            .height(px(24))
            .border_radius(px(3))
            .background(WHITE);
        Rectangle::new()
            .x(px(408))
            .y(px(32))
            .width(px(360))
            .height(px(384))
            .border_radius(px(24))
            .background(Color(0x1a2033ff))
            .child(label(35, 12, 700, MINT, "ORBIT    /    01"))
            .child(label(73, 40, 750, WHITE, "Phase Lock"))
            .child(label(140, 16, 500, DIM, &cue))
            .child(
                label(
                    192,
                    14,
                    600,
                    WHITE,
                    level.map(|n| format!("{n}  /  {LEVELS}    LOCKED")),
                )
                .id("score"),
            )
            .child(
                Rectangle::new()
                    .x(px(40))
                    .y(px(242))
                    .width(px(280))
                    .height(px(8))
                    .background(Color(0x343e5cff))
                    .border_radius(px(4))
                    .child(
                        Rectangle::new()
                            .x(px(112))
                            .width(px(56))
                            .height(px(8))
                            .background(MINT),
                    )
                    .child(cursor),
            )
            .child(
                Button::new()
                    .id("lock")
                    .x(px(40))
                    .y(px(296))
                    .width(px(280))
                    .height(px(52))
                    .text(finished.map(|ready| if *ready { "Play again" } else { "Lock plate" }))
                    .background(MINT)
                    .color(INK)
                    .font_weight(700)
                    .font_size(px(17))
                    .border_radius(px(14))
                    .on_clicked(state.action(Game::tap)),
            )
    }
}

fn label(y: i32, size: i32, weight: i64, color: Color, text: impl IntoBinding<String>) -> Text {
    Text::new()
        .x(px(40))
        .y(px(y))
        .width(px(284))
        .height(px(size + 10))
        .text(text)
        .color(color)
        .font_size(px(size))
        .font_weight(weight)
}

pub fn game() -> App {
    let state = State::new(Game::default());
    let board = GeometryHandle::for_scene_view(false);
    // Most ticks move the cursor and the tower without changing the score,
    // message, controls or the clock's running state.
    let finished = state.select(Game::finished);
    let geometry = board.clone();
    let tower = state.view(move |game| game.tower().observe(&geometry));
    app(move || {
        let clock = state.clone();
        let click = state.clone();
        let target = board.clone();
        Window::new()
            .title("Phase Lock")
            .width(px(800))
            .height(px(448))
            .resizable(false)
            .background(INK)
            .child(
                GameClock::new()
                    .running(finished.map(|done| !done))
                    .steps_per_second(60)
                    .on_step(move |dt, _, _| clock.update(|g| g.step(dt))),
            )
            .child(tower.clone())
            .child(
                TouchArea::new()
                    .id("playfield")
                    .accessible_name("3D tower")
                    .width(px(416))
                    .height(px(448))
                    .on_pointer_event(move |event| {
                        if event.kind == PointerEventKind::Down
                            && !target
                                .scene_view()
                                .pick(Point2D::new(event.x, event.y))
                                .is_empty()
                        {
                            click.update(Game::tap);
                        }
                    }),
            )
            .child(Game::controls(&state, &finished))
    })
}
