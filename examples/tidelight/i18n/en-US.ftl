title = Tidelight
quay = Dawn Wharf
bay = Moon Crossing
tower = Beacon Hall
chapter = 0{ $part }   /   { $place }
pause = Pause
sentinel = The Bell Sentinel
saved = Lantern lit  ·  Checkpoint saved
defeat = Defeat the Bell Sentinel
open = Cross the tide gate
need = Find { $n } more embers
gear = Outfit
reset = Return
watching = Guided run  ·  Move to take control
ready = The tide gate is open
warning = Keep moving across the broken bridge
objective = Collect at least { $n } embers and reach the gate
proceed = The guided run will continue automatically
stats = Score { $score }     /     { $seconds } s
slash = Cut
dash = Dash
wave = Tide
jump = Jump
story = Carry the embers across the bay. Wake the lighthouse before the last tide.
start = Set sail
demo = Watch a run
bindings = A/D move  ·  W/Space jump ×2  ·  J cut  ·  K dash  ·  L tide
paused = Paused
lost = Light faded
clear = Passage clear
won = The beacon shines
pause-hint = Press F in play for effect data. Strike as red bolts approach to deflect them.
epilogue = The sea road is open. The fleet can find its way home.
retry-hint = Return to the last lit lantern with full health.
next-hint = Your embers and compass seals carry over.
totals = Embers { $gold }    /    Seals { $seals } of 3    /    Score { $score }
resume = Resume
retry = Relight
next = Next crossing
again = New voyage
restart-level = Replay leg
menu = Title
muted = Muted
audio = Audio
indirect = Indirect
drop = Drop
fx-clock = FX  #{ $n }  ·  { $backend }  ·  committed { $t }
fx-slots = Alive { $n } at { $t }   /   Feedback { $events }
fx-delivery = Sent { $a }   /   Delivered { $b }   /   Skipped { $c }
fx-art = Live   { $a } draws   { $b } batches   { $c } joints
fx-water = Live   { $a } breaks   { $b } signals   { $c } m³
fx-prev = Previous
fx-next = Next
fx-hold = Freeze FX
fx-live = Live FX
promise = A promise at sea

fx-source-row = { $name }   ·   Target { $n }
fx-earlier-layer = Previous FX
fx-later-layer = Next FX
fx-last-event = Last event
fx-region-row = { $name }   { $used } / { $wanted }  ·  { $reason ->
    [Required] Protected
    [Visible] Visible
    [Reduced] Reduced
    [OutsideView] Outside view
    [VolumeBudget] Volume limit
    [ParticleBudget] Particle limit
   *[other] Waiting
    }
fx-trace-row = { $channel }  ·  { $status ->
    [Delivered] Delivered
    [NoEvent] No input this frame
    [NotSubscribed] No listener
    [OutsideBounds] Outside the receiver
    [NoCapacity] Event queue full
    [MissingAsset] Missing resource
    [Disabled] Disabled emitter
    [Culled] Hidden
    [Sheet] Baked flipbook
    [Reduced] Reduced capacity
    [AwaitingReadback] Waiting for device observation
    [AwaitingSimulation] Waiting for simulation
    [TraceTruncated] History truncated
   *[other] No instance
    }

rehearsal = Rehearsal   { $tick } / { $total }
stage-to-live = Live simulation
stage-to-bake = Play baked take
stage-pause = Pause
stage-start = Restart

fx-fold = Hide scene list
fx-show = Browse scene
fx-selection = Scene   ·   Emitters   { $n }
fx-any = All
fx-clear = Clear filters
by-asset = Asset   { $v }
by-source = Instance   { $v }
by-camera = View   { $v }
by-event = Event   { $v }
by-emitter = FX   { $v }
fx-columns = Instance    /    Emitter    /    Event    /    Assigned slots
fx-select-row = #{ $n }      { $title }      ·      { $event }      ·      { $used } / { $wanted }
fx-no-matches = No matching emitters in this frame
fx-pager = { $n }   /   { $total }
fx-previous-page = Previous page
fx-next-page = Next page

fx-budget-row = { $tier }   ·   { $slots } slots   ·   { $lamps } lights   { $source ->
    [cpu] CPU fallback
   *[requested] { "" }
    }
