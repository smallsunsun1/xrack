"""NVDA scratchpad probe for the process on the test's private desktop."""

import traceback
from pathlib import Path

import api
import controlTypes
import globalPluginHandler
import speech
import synthDriverHandler
import textInfos
import wx

BASE = Path(__file__).resolve().parents[2]


class GlobalPlugin(globalPluginHandler.GlobalPlugin):
    def __init__(self):
        super().__init__()
        self.pid = int((BASE / "app.pid").read_text())
        self.polls = 0
        synthDriverHandler.setSynth("draftAudio")
        wx.CallLater(1200, self.inspect)

    def inspect(self):
        try:
            self.polls += 1
            synth = synthDriverHandler.getSynth()
            if not synth or synth.name != "draftAudio":
                raise AssertionError("The private WAV synthesizer was not loaded")
            labels = (
                ("富文本便笺", "粗体")
                if (BASE / "zh").is_file()
                else ("Rich notes", "Bold")
            )
            found = {}
            queue = [
                node
                for node in api.getDesktopObject().children
                if node.processID == self.pid
            ]
            for node in queue:
                if len(queue) > 256:
                    raise AssertionError("Unexpected accessibility tree size")
                if node.processID != self.pid:
                    continue
                queue.extend(node.children)
                if node.name in labels and node.role in (
                    controlTypes.Role.EDITABLETEXT,
                    controlTypes.Role.BUTTON,
                ):
                    found[node.name] = node
            if len(found) < 2:
                if self.polls == 20:
                    raise AssertionError("Draft editor and Bold control not found")
                wx.CallLater(500, self.inspect)
                return
            editor, bold = (found[key] for key in labels)
            speech.cancelSpeech()
            synth.capture = True
            speech.speakObject(editor, reason=controlTypes.OutputReason.FOCUS)
            info = editor.makeTextInfo(textInfos.POSITION_FIRST)
            info.expand(textInfos.UNIT_LINE)
            speech.speakTextInfo(
                info,
                unit=textInfos.UNIT_LINE,
                reason=controlTypes.OutputReason.CARET,
            )
            speech.speakObject(bold, reason=controlTypes.OutputReason.FOCUS)
            wx.CallLater(120, self.finish, synth, 0)
        except Exception:
            (BASE / "error.txt").write_text(traceback.format_exc(), encoding="utf-8")
            (BASE / "done").touch()
            raise

    def finish(self, synth, attempt):
        path = BASE / "spoken.txt"
        if attempt < 90 and (
            not path.is_file() or "button" not in path.read_text(encoding="utf-8")
        ):
            wx.CallLater(120, self.finish, synth, attempt + 1)
            return
        synth.capture = False
        (BASE / "done").touch()
