//! Field projections live with the screen. No ECS borrows or UI objects
//! cross the simulation thread boundary.
use crate::RunningGame;
use xrack_ecs::{Component, Entity};

type Binding<U> = Box<dyn FnMut(&RunningGame, &mut U) -> bool>;
pub struct FieldBindings<U>(Vec<Binding<U>>);
impl<U> Default for FieldBindings<U> {
    fn default() -> Self {
        Self(Vec::new())
    }
}
impl<U> FieldBindings<U> {
    /// Resolve a live entity on each presentation. A row revision gates the
    /// read. Only a changed field value reaches the generated UI setter.
    pub fn bind<C: Component, T: PartialEq + Clone + 'static>(
        &mut self,
        entity: impl Fn(&RunningGame) -> Option<Entity> + 'static,
        read: impl Fn(&C) -> T + 'static,
        write: impl FnMut(&mut U, Option<T>) + 'static,
    ) {
        self.project(
            move |game| {
                let id = entity(game);
                (id, id.and_then(|id| game.app.world.row_revision::<C>(id)))
            },
            move |game, (id, _)| id.and_then(|id| game.app.world.get::<C>(id)).map(&read),
            write,
        );
    }

    /// Project a singleton resource without polling its fields every frame.
    pub fn resource<R: xrack_ecs::Resource, T: PartialEq + Clone + 'static>(
        &mut self,
        read: impl Fn(&R) -> T + 'static,
        write: impl FnMut(&mut U, Option<T>) + 'static,
    ) {
        self.project(
            |game| game.app.world.resource_stamp::<R>(),
            move |game, _| game.app.world.resource::<R>().map(&read),
            write,
        );
    }

    fn project<K: PartialEq + 'static, T: PartialEq + Clone + 'static>(
        &mut self,
        stamp: impl Fn(&RunningGame) -> K + 'static,
        read: impl Fn(&RunningGame, &K) -> Option<T> + 'static,
        mut write: impl FnMut(&mut U, Option<T>) + 'static,
    ) {
        let mut prior = None;
        let mut output = None;
        self.0.push(Box::new(move |game, ui| {
            let key = stamp(game);
            if prior.as_ref() == Some(&key) {
                return false;
            }
            let value = read(game, &key);
            let changed = output.as_ref() != Some(&value);
            if changed {
                write(ui, value.clone());
                output = Some(value);
            }
            prior = Some(key);
            changed
        }));
    }
    pub fn first<C: Component, T: PartialEq + Clone + 'static>(
        &mut self,
        read: impl Fn(&C) -> T + 'static,
        write: impl FnMut(&mut U, Option<T>) + 'static,
    ) {
        self.bind(
            |game| game.app.world.query::<C>().next().map(|(id, _)| id),
            read,
            write,
        );
    }
    pub fn update(&mut self, game: &RunningGame, ui: &mut U) -> usize {
        self.0.iter_mut().map(|f| usize::from(f(game, ui))).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Component)]
    struct Vitals {
        hp: i64,
        gold: i64,
    }
    #[test]
    fn detached_and_replaced_entities_clear_only_their_own_fields() -> std::io::Result<()> {
        let mut game =
            crate::Game::new("test")?.start(crate::map::WorldMap::new([6, 6], [16, 16])?)?;
        let mut bindings = FieldBindings::<Vec<Option<i64>>>::default();
        bindings.first(|v: &Vitals| v.hp, |ui, n| ui.push(n));
        let mut ui = Vec::new();
        let actor = game.app.world.spawn((Vitals { hp: 7, gold: 3 },));
        assert_eq!(bindings.update(&game, &mut ui), 1);
        game.app.world.get_mut::<Vitals>(actor).unwrap().gold = 8;
        assert_eq!(bindings.update(&game, &mut ui), 0);
        game.app.world.get_mut::<Vitals>(actor).unwrap().hp = 4;
        assert_eq!(bindings.update(&game, &mut ui), 1);
        game.app.world.despawn(actor);
        bindings.update(&game, &mut ui);
        game.app.world.spawn((Vitals { hp: 12, gold: 0 },));
        bindings.update(&game, &mut ui);
        assert_eq!(ui, [Some(7), Some(4), None, Some(12)]);
        Ok(())
    }
}
