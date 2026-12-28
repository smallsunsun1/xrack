use super::{EditError, Registry};
use crate::audio::{SoundFinished, SoundSource};
pub(super) fn expose(reg: &mut Registry) -> Result<(), EditError> {
    reg.register_method::<SoundSource, (), ()>("SoundSource", "play-sound", &[], |source, ()| {
        source.play();
        Ok(())
    })?;
    reg.register_method::<SoundSource, (), ()>("SoundSource", "stop-sound", &[], |source, ()| {
        source.stop();
        Ok(())
    })?;
    reg.register_method::<SoundSource, (bool,), ()>(
        "SoundSource",
        "pause-sound",
        &["paused"],
        |source, (paused,)| {
            source.playing = !paused;
            Ok(())
        },
    )?;
    reg.register_query::<SoundSource, (), i64>("SoundSource", "sound-frame", &[], |source, ()| {
        Ok(i64::try_from(source.cursor).unwrap_or(i64::MAX))
    })?;
    reg.register_event::<SoundSource, SoundFinished, ()>(
        "SoundSource",
        "sound-finished",
        &[],
        |e| Some((e.actor, ())),
    )
}
