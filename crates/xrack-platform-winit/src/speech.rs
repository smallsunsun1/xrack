//! Options and results for the system's spoken audio output.

/// How an utterance left the current speech queue.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SpeechOutcome {
    /// The speech engine finished playing the utterance.
    Completed,
    /// Playback was stopped or replaced by another utterance.
    Stopped,
}

/// Voice selection and speed for a spoken utterance.
#[derive(Clone, Debug, PartialEq)]
pub struct SpeechOptions {
    /// A BCP 47 language tag, such as `zh-CN`. None uses the system voice.
    pub language: Option<String>,
    /// Relative to the platform's normal rate, between 0.5 and 2.
    pub rate: f32,
}

impl Default for SpeechOptions {
    fn default() -> Self {
        Self {
            language: None,
            rate: 1.0,
        }
    }
}

impl SpeechOptions {
    pub(crate) fn validate(&self, text: &str) -> Result<(), String> {
        if text.trim().is_empty() {
            return Err("There is no text to read.".into());
        }
        if !(0.5..=2.0).contains(&self.rate) {
            return Err("The speech rate must be between 0.5 and 2.".into());
        }
        if self
            .language
            .as_ref()
            .is_some_and(|language| language.trim().is_empty())
        {
            return Err("The speech language is empty.".into());
        }
        Ok(())
    }
}
