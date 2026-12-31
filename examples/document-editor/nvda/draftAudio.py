"""File-only NVDA test synthesizer. Loaded in a temporary scratchpad."""

from pathlib import Path

import synthDriverHandler
import wx
from comtypes.client import CreateObject
from speech.commands import IndexCommand
from synthDriverHandler import synthDoneSpeaking, synthIndexReached

BASE = Path(__file__).resolve().parents[2]


class SynthDriver(synthDriverHandler.SynthDriver):
    name = "draftAudio"
    description = "Draft offline speech"
    supportedSettings = ()
    supportedCommands = frozenset({IndexCommand})
    supportedNotifications = frozenset({synthDoneSpeaking, synthIndexReached})
    capture = False
    count = 0

    @classmethod
    def check(cls):
        return True

    def speak(self, speechSequence):
        try:
            self.render(speechSequence)
        finally:
            for item in speechSequence:
                if isinstance(item, IndexCommand):
                    wx.CallAfter(synthIndexReached.notify, synth=self, index=item.index)
            wx.CallAfter(synthDoneSpeaking.notify, synth=self)

    def render(self, speechSequence):
        # This flag is held only while the probe visits this run's controls.
        if not self.capture:
            return
        phrase = " ".join(
            entry for entry in speechSequence if isinstance(entry, str)
        ).strip()
        if not phrase:
            return
        self.count += 1
        file = BASE / f"sample{self.count}.wav"
        out = CreateObject("SAPI.SpFileStream", dynamic=True)
        voice = CreateObject("SAPI.SpVoice", dynamic=True)
        language = "804" if (BASE / "zh").is_file() else "409"
        tokens = voice.GetVoices("Language=" + language, "")
        if tokens.Count:
            voice.Voice = tokens.Item(0)
        out.Open(str(file), 3, False)
        try:
            voice.AudioOutputStream = out
            voice.Speak(phrase, 16)  # SVSFIsNotXML, synchronous, bound to an open file
        finally:
            out.Close()
        with (BASE / "spoken.txt").open("a", encoding="utf8") as record:
            print(" ".join(phrase.split()), file=record)

    def cancel(self):
        pass

    def pause(self, switch):
        pass
