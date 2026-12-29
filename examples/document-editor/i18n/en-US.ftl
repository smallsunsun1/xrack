insert-image = Insert image…
image-description = Image description
alt-help = Describe the image for people who cannot see it.
apply = Apply
cancel = Cancel
document = Document
preview = Document preview
editing-section = Editing section { $number }
section-label = Section { $number }
edit-section = Edit section { $number }
image-label = Image { $number }
edit-alt = Edit description of image { $number }
alt-text = Alt text…
remove = Remove
remove-image = Remove image { $number }
edit = Edit
replace-with = Replace with
open = Open…
open-document = Open document
save-as = Save as…
save-document = Save document
discard = Discard unsaved changes?
lost = Your current edits will be lost.
bold = Bold
italic = Italic
underline = Underline
strike = Strike
mono = Code
color = Color…
reset = Auto color
clear = Clear style
text-color = Text color
undo = Undo
redo = Redo
find = Find
find-document = Find in document
find-next = Find next
replace = Replace
replace-all = Replace all
draft-unsaved = Draft · Unsaved
draft-title = Draft · XRack
show-characters = Show character count
count-characters = { $count } characters
count-words = { $count } words
word-goal = { $count } / { $goal } words
status = { $state ->
    [ready] Ready
    [editing] Editing
    [opened] Opened
    [saved] Saved
    [undo] Undo
    [redo] Redo
    [not-found] No matches
    [match] Match selected
    [replace-one] Replaced one match
    [replace-all] Replaced { $count } matches
    [select-first] Select text to format
    [formatted] Selection formatted
    [inserted] Image inserted
    [removed] Image removed
    [described] Description updated
   *[other] { $state }
    }

mark-mixed = − { $name }
mark-all = Formatting applied
mark-some = Formatting applied to part of the selection
link-preview = Link to { $href }

demo-window = Draft · Live preview
demo-title = Live preview
demo-source = Source
demo-output = Preview
demo-select = Select all
demo-copy = Copy selection
demo-lines = { $count ->
    [one] 1 line
   *[other] { $count } lines
    }
demo-composing = Composing “{ $text }”
demo-target = Link selected — { $href }
demo-hint = Edit the source or select text in the preview. Hover over a link to see its destination.
demo-markdown-source = **A walk by the river**

    Meet at the *south gate* at 8:30. The path follows the old railway down to the water.

    Bring a camera and comfortable shoes. The last 500 metres are on gravel.

    See the [trail map](#map) and [meeting point](#gate).
demo-html-source =
    <p><b>After the rain</b></p>
    <p>The boardwalk has reopened. Take the <i>east path</i> past the bird hide.</p>
    <p>Listen for kingfishers around the footbridge. The best light is just before sunset.</p>
    <p><a href="#bridge">Find the footbridge</a></p>
