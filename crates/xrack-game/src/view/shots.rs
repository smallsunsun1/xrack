//! The shot list is a projection of the camera track, never a second clock.
//! The outgoing curve belongs to its starting camera. Actor tracks keep
//! their absolute times, so shortening a film may fail validation.
use super::cinematic::{Cinematic, MAX_FRAME, Shot};
use std::io;

#[derive(Clone, Copy, Debug)]
pub struct ShotSpan<'a> {
    pub index: usize,
    pub first: u32,
    pub last: u32,
    pub key: &'a Shot,
}

pub enum ShotEdit {
    Apply { name: String, frames: u32 },
    Earlier,
    Later,
    Duplicate,
}

impl Cinematic {
    pub fn shots(&self) -> impl Iterator<Item = ShotSpan<'_>> {
        let mut keys = self.camera.iter().enumerate().peekable();
        std::iter::from_fn(move || {
            let (index, (&first, key)) = keys.next()?;
            let last = keys.peek().map_or(self.end, |(_, (next, _))| **next - 1);
            Some(ShotSpan {
                index,
                first,
                last,
                key,
            })
        })
    }

    pub fn shot_at(&self, frame: u32) -> Option<ShotSpan<'_>> {
        self.shots()
            .find(|shot| (shot.first..=shot.last).contains(&frame))
    }

    /// Ripple following camera keys. Commit the complete edit or nothing,
    /// returning the first frame of the moved / newly selected shot.
    pub fn edit_shot(&mut self, frame: u32, edit: ShotEdit) -> io::Result<u32> {
        self.validate(|_| true)?;
        let mut index = self
            .shot_at(frame)
            .ok_or_else(|| io::Error::other("Select a camera shot"))?
            .index;
        let mut shots: Vec<_> = self
            .shots()
            .map(|s| (s.last - s.first + 1, s.key.clone()))
            .collect();
        match edit {
            ShotEdit::Apply { name, frames } if (1..=MAX_FRAME + 1).contains(&frames) => {
                shots[index].0 = frames;
                shots[index].1.name = name.trim().to_owned();
            }
            ShotEdit::Duplicate => {
                shots.insert(index + 1, shots[index].clone());
                index += 1;
            }
            ShotEdit::Earlier if index > 0 => {
                shots.swap(index, index - 1);
                index -= 1;
            }
            ShotEdit::Later if index + 1 < shots.len() => {
                shots.swap(index, index + 1);
                index += 1;
            }
            _ => {
                return Err(io::Error::other(
                    "Invalid shot duration or move past track boundary",
                ));
            }
        }
        let mut cursor = *self
            .camera
            .first_key_value()
            .ok_or_else(|| io::Error::other("Empty camera track"))?
            .0;
        let mut next = self.clone();
        next.camera.clear();
        let mut selected = cursor;
        for (i, (length, key)) in shots.into_iter().enumerate() {
            if i == index {
                selected = cursor;
            }
            next.camera.insert(cursor, key);
            cursor += length;
        }
        next.end = cursor - 1;
        next.validate(|_| true).map_err(|_| {
            io::Error::other("Check shot name, film length and actor keys beyond the new end")
        })?;
        *self = next;
        Ok(selected)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::{CameraCurve, OrbitRig};

    #[test]
    fn cuts_follow_shots_but_actor_events_stay_on_the_clock() {
        let mut film = Cinematic {
            end: 39,
            ..Default::default()
        };
        let mut rig = OrbitRig::default();
        let a = Shot::capture(rig.pose(), CameraCurve::Cut);
        let mut pose = rig.pose();
        pose.center[0] += 10.;
        assert!(rig.restore(pose));
        let b = Shot::capture(rig.pose(), CameraCurve::Linear);
        film.camera.extend([(5, a.clone()), (15, b.clone())]);
        film.actors.entry(1).or_default().cues.insert(35, 42);
        assert!(film.shot_at(4).is_none());
        assert_eq!(film.camera_at(14.99), Some(a.pose()));
        assert_eq!(film.camera_at(15.), Some(b.pose()));
        assert_eq!(film.edit_shot(12, ShotEdit::Later).unwrap(), 30);
        assert_eq!(film.camera[&5], b);
        assert_eq!(film.edit_shot(39, ShotEdit::Earlier).unwrap(), 5);
        let before = film.clone();
        for frames in [0, 1, u32::MAX] {
            assert!(
                film.edit_shot(
                    6,
                    ShotEdit::Apply {
                        name: "wide".into(),
                        frames
                    }
                )
                .is_err()
            );
            assert_eq!(film, before);
        }
        film.edit_shot(
            5,
            ShotEdit::Apply {
                name: "开场".into(),
                frames: 20,
            },
        )
        .unwrap();
        assert_eq!(film.shot_at(24).unwrap().key.name, "开场");
        assert_eq!(film.edit_shot(5, ShotEdit::Duplicate).unwrap(), 25);
        assert_eq!(film.end, 69);
        assert_eq!(film.camera[&45], b);
        assert_eq!(film.actors, before.actors);
        let json = serde_json::to_vec(&film).unwrap();
        assert_eq!(serde_json::from_slice::<Cinematic>(&json).unwrap(), film);
    }
}
