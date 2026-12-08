use std::collections::VecDeque;

use seed_labyrinth_ui::SeedLabyrinth;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;
use xrack_testing::{Size, UiDriver};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Both {
    native: UiDriver<SeedLabyrinth>,
    live: UiDriver<Instance>,
}

impl Both {
    fn open() -> TestResult<Self> {
        let source = "examples/beacon-relay/seed-labyrinth.xr";
        let preview = xrack_compiler::prepare_preview(
            include_str!("seed-labyrinth.xr"),
            source,
            Default::default(),
        )?;
        let (program, _) = Program::from_module_with_file_resources(&preview.module, source, None)?;
        let live = program.create("SeedLabyrinth")?;
        live.set("automatic", false.into())?;
        let mut native = SeedLabyrinth::new();
        native.set_automatic(false);
        let size = Size::new(790.0, 465.0);
        Ok(Self {
            native: UiDriver::headless(native, size),
            live: UiDriver::headless(live, size),
        })
    }

    fn records(&self, name: &str) -> TestResult<Vec<i64>> {
        match self.live.component().get(name)? {
            Value::IntList(items) => Ok(items),
            Value::IntModel(model) => Ok(model.snapshot()),
            _ => Err(format!("missing integer model {name}").into()),
        }
    }

    fn check(&self) -> TestResult {
        let native = self.native.component();
        let live = self.live.component();
        for (name, expected) in [
            ("seed", native.get_seed().into()),
            ("columns", native.get_columns().into()),
            ("rows", native.get_rows().into()),
            ("entrance", native.get_entrance().into()),
            ("exit", native.get_exit().into()),
            ("revision", native.get_revision().into()),
            ("player", native.get_player().into()),
            ("walking", native.get_walking().into()),
            ("arrived", native.get_arrived().into()),
        ] {
            assert_eq!(live.get(name)?, expected, "{name}");
        }
        assert_eq!(self.records("tiles")?, native.get_tiles());
        assert_eq!(self.records("solution")?, native.get_solution());
        assert_eq!(self.records("dead-ends")?, native.get_dead_ends());
        assert_eq!(live.take_error(), None);
        Ok(())
    }

    fn run(
        &mut self,
        name: &str,
        args: &[Value],
        action: impl FnOnce(&mut SeedLabyrinth) -> Option<Value>,
    ) -> TestResult<Option<Value>> {
        let mut native = None;
        let mut live = None;
        self.native.update(|ui| native = action(ui));
        self.live.update(|ui| live = Some(ui.invoke(name, args)));
        assert_eq!(native, live.ok_or("missing interpreter result")??, "{name}");
        self.check()?;
        Ok(native)
    }

    fn generate(&mut self, seed: i64, width: i64, height: i64, cuts: i64, ok: bool) -> TestResult {
        let result = self.run(
            "generate",
            &[seed.into(), width.into(), height.into(), cuts.into()],
            |ui| Some(ui.invoke_generate(seed, width, height, cuts).into()),
        )?;
        assert_eq!(result, Some(ok.into()));
        Ok(())
    }

    fn navigate(&mut self, cell: i64, ok: bool) -> TestResult {
        let result = self.run("navigate", &[cell.into()], |ui| {
            Some(ui.invoke_navigate(cell).into())
        })?;
        assert_eq!(result, Some(ok.into()));
        Ok(())
    }

    fn probe(&mut self, cell: i64, hit: bool) -> TestResult {
        self.run("probe", &[cell.into()], |ui| {
            ui.invoke_probe(cell);
            None
        })?;
        assert_eq!(self.native.component().get_ray_body() > 0, hit);
        let Value::Int(body) = self.live.component().get("ray-body")? else {
            return Err("missing ray result".into());
        };
        assert_eq!(body > 0, hit);
        Ok(())
    }
}

fn neighbors(cell: usize, columns: usize, count: usize) -> impl Iterator<Item = usize> {
    [
        (cell % columns > 0).then(|| cell - 1),
        (cell % columns + 1 < columns).then_some(cell + 1),
        cell.checked_sub(columns),
        (cell + columns < count).then_some(cell + columns),
    ]
    .into_iter()
    .flatten()
}

fn verify_grid(ui: &SeedLabyrinth, wide: usize, high: usize, cuts: usize) {
    let tiles = ui.get_tiles();
    let cols = wide * 2 + 1;
    let rows = high * 2 + 1;
    assert_eq!(ui.get_columns() as usize, cols);
    assert_eq!(ui.get_rows() as usize, rows);
    assert_eq!(tiles.len(), cols * rows);
    for (index, tile) in tiles.iter().enumerate() {
        let x = index % cols;
        let y = index / cols;
        if x == 0 || y == 0 || x == cols - 1 || y == rows - 1 || x % 2 == 0 && y % 2 == 0 {
            assert_eq!(*tile, 1, "wall at {x},{y}");
        } else if x % 2 == 1 && y % 2 == 1 {
            assert_eq!(*tile, 0, "room at {x},{y}");
        } else {
            assert!(matches!(tile, 0 | 1));
        }
    }
    let entrance = ui.get_entrance() as usize;
    let exit = ui.get_exit() as usize;
    assert_eq!(entrance, cols + 1);
    assert_ne!(entrance, exit);
    let mut distances = vec![None; tiles.len()];
    let mut pending = VecDeque::from([entrance]);
    distances[entrance] = Some(0);
    while let Some(cell) = pending.pop_front() {
        let next_distance = distances[cell].map(|distance| distance + 1);
        for next in neighbors(cell, cols, tiles.len()) {
            if tiles[next] == 0 && distances[next].is_none() {
                distances[next] = next_distance;
                pending.push_back(next);
            }
        }
    }
    let floors = tiles.iter().filter(|&&tile| tile == 0).count();
    assert_eq!(floors, wide * high * 2 - 1 + cuts);
    assert_eq!(distances.iter().flatten().count(), floors);
    let room_cells =
        (0..tiles.len()).filter(|index| index % cols % 2 == 1 && index / cols % 2 == 1);
    assert_eq!(
        distances[exit],
        room_cells
            .clone()
            .filter_map(|index| distances[index])
            .max(),
    );
    let expected_tips: Vec<_> = room_cells
        .filter(|&index| {
            neighbors(index, cols, tiles.len())
                .filter(|&p| tiles[p] == 0)
                .count()
                == 1
        })
        .map(|index| index as i64)
        .collect();
    let mut tips = ui.get_dead_ends();
    tips.sort_unstable();
    assert_eq!(tips, expected_tips);

    let solution = ui.get_solution();
    assert_eq!(solution.first(), Some(&ui.get_entrance()));
    assert_eq!(solution.last(), Some(&ui.get_exit()));
    assert_eq!(
        Some(solution.len()),
        distances[exit].map(|distance| distance + 1)
    );
    for edge in solution.windows(2) {
        let next = edge[1] as usize;
        assert_eq!(tiles[next], 0);
        assert!(neighbors(edge[0] as usize, cols, tiles.len()).any(|cell| cell == next));
    }
}

#[test]
fn seeds_reproduce_layout_and_shortcuts_keep_every_room_reachable() -> TestResult {
    let mut both = Both::open()?;
    both.generate(41, 7, 5, 0, true)?;
    verify_grid(both.native.component(), 7, 5, 0);
    let original = both.native.component().get_tiles();
    let old_route = both.native.component().get_solution();
    let original_model = both.live.component().get("tiles")?;
    both.generate(42, 7, 5, 0, true)?;
    assert_ne!(both.native.component().get_tiles(), original);
    both.generate(41, 7, 5, 6, true)?;
    verify_grid(both.native.component(), 7, 5, 6);
    for (original, current) in original.iter().zip(both.native.component().get_tiles()) {
        if *original == 0 {
            assert_eq!(current, 0, "shortcuts preserve existing passages");
        }
    }
    both.generate(41, 7, 5, 0, true)?;
    assert_eq!(both.native.component().get_tiles(), original);
    assert_eq!(both.native.component().get_solution(), old_route);
    if let Value::IntModel(model) = original_model {
        assert_eq!(model.snapshot(), original);
    }
    Ok(())
}

#[test]
fn generated_walls_collide_and_the_rover_follows_a_shared_open_route() -> TestResult {
    let mut both = Both::open()?;
    both.generate(-17, 5, 5, 3, true)?;
    let entry = both.native.component().get_entrance();
    let exit = both.native.component().get_exit();
    let route = both.native.component().get_solution();
    both.probe(0, true)?;
    both.probe(entry, false)?;
    both.probe(exit, false)?;
    both.navigate(0, false)?;
    both.navigate(exit, true)?;
    for &tile in route.iter().skip(1) {
        both.run("step", &[], |ui| {
            ui.invoke_step();
            None
        })?;
        assert_eq!(both.native.component().get_player(), tile);
    }
    assert!(both.native.component().get_arrived());
    assert!(!both.native.component().get_walking());
    Ok(())
}

#[test]
fn supported_size_limits_and_invalid_options_preserve_playable_state() -> TestResult {
    let mut both = Both::open()?;
    both.generate(i64::MIN, 2, 2, 1, true)?;
    verify_grid(both.native.component(), 2, 2, 1);
    both.generate(i64::MAX, 24, 24, 64, true)?;
    verify_grid(both.native.component(), 24, 24, 64);
    let prior = both.native.component().get_tiles();
    let revision = both.native.component().get_revision();
    both.generate(1, i64::MAX, i64::MIN, 0, false)?;
    both.generate(1, 2, 2, -1, false)?;
    both.generate(1, 2, 2, 2, false)?;
    assert_eq!(both.native.component().get_revision(), revision);
    assert_eq!(both.native.component().get_tiles(), prior);
    Ok(())
}
