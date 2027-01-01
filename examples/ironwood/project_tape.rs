//! The optional project snapshot is a host concern. The input stream and
//! deterministic match header are shared with the standalone simulation.
use crate::{
    battle::Battle,
    link::{Event, PROJECT, match_header, read_header},
    maps::Scenario,
};
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read, Seek, Write},
    path::Path,
};

/// Use the spectator wire representation for both streaming playback and
/// restoring at the end of a recording. A partial input is an error, even at EOF.
pub(crate) struct Tape {
    input: BufReader<File>,
    pub assets: std::rc::Rc<xrack_game_editor::assets::Assets>,
}
impl Tape {
    pub fn create(
        path: &Path,
        seed: u64,
        scenario: Option<&Scenario>,
        snapshot: Option<File>,
    ) -> io::Result<File> {
        let mut file = File::create_new(path)?;
        if let Some(mut input) = snapshot {
            file.write_all(PROJECT)?;
            io::copy(&mut input, &mut file)?;
        }
        match_header(&mut file, seed, scenario)?;
        Ok(file)
    }
    pub fn open(path: &Path) -> io::Result<(Battle, Self)> {
        let mut input = BufReader::new(File::open(path)?);
        let mut magic = [0; 4];
        input.read_exact(&mut magic)?;
        let assets = if &magic == PROJECT {
            xrack_game_editor::ipc::pack::read_snapshot(&mut input)?
        } else {
            input.rewind()?;
            Default::default()
        };
        let game = read_header(&mut input)?;
        Ok((
            game,
            Self {
                input,
                assets: std::rc::Rc::new(assets),
            },
        ))
    }
    pub fn next_event(&mut self) -> io::Result<Option<Event>> {
        if self.input.fill_buf()?.is_empty() {
            return Ok(None);
        }
        Event::read(&mut self.input).map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::battle::Pos;
    #[test]
    fn command_files_round_trip_refuse_overwrite_and_reject_truncated_inputs() -> io::Result<()> {
        let path = std::env::temp_dir().join(format!(
            "ironwood-{}-{}.iw",
            std::process::id(),
            Battle::new().wilds.seed
        ));
        let mut file = Tape::create(&path, 73, None, None)?;
        let input = Event::input("map-order", Pos::default(), Pos(-6., -1.)).unwrap();
        input.write(&mut file)?;
        Event::Step.write(&mut file)?;
        assert_eq!(
            Tape::create(&path, 88, None, None).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        let (state, mut t) = Tape::open(&path)?;
        assert_eq!(state.wilds.seed, 73);
        assert_eq!(t.next_event()?, Some(input));
        assert_eq!(t.next_event()?, Some(Event::Step));
        assert_eq!(t.next_event()?, None);
        file.write_all(&[1, 0, 0])?;
        assert_eq!(
            t.next_event().unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
        drop(t);
        drop(file);
        std::fs::remove_file(path)?;
        assert!(read_header(&mut &b"IW06"[..]).is_err());
        Ok(())
    }
}
