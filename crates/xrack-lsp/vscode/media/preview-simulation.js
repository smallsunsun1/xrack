// The webview requests one step at a time and inspects the displayed frame
// before requesting another. A redraw with the same counter is not a step.
function createSimulationControls(document, send, currentView) {
    const simulationControls = document.getElementById('simulation-controls');
    const pauseSimulation = document.getElementById('pause-simulation');
    const stepSimulation = document.getElementById('step-simulation');
    const watchSimulation = document.getElementById('watch-simulation');
    const simulationState = document.getElementById('simulation-state');
    const simulationSummary = document.getElementById('simulation-summary');
    const simulationValues = document.getElementById('simulation-values');
    const watchResult = document.getElementById('watch-result');
    const searchLimit = 120;
    let previousValues = new Map();
    let clockView;
    let clockPaused = false;
    let manualSteps = 0;
    let watched;
    let search;

    const timeline = document.getElementById('game-timeline');
    const record = document.getElementById('record-simulation');
    const back = document.getElementById('history-back');
    const forward = document.getElementById('history-forward');
    const range = document.getElementById('history-range');
    const counter = document.getElementById('history-counter');
    const notice = document.getElementById('history-notice');
    let history;

    function updateHistoryButtons() {
        const enabled = Boolean(history?.recording);
        const count = history?.count ?? 0;
        record.disabled = Boolean(search);
        back.disabled = Boolean(search) || !enabled || !history.index;
        forward.disabled = Boolean(search) || !enabled || history.index + 1 >= count;
        range.disabled = Boolean(search) || count < 2;
    }

    function showNotice(message) {
        notice.textContent = message || '';
        notice.hidden = !message;
    }

    function showIndex(index) {
        const count = history?.count ?? 0;
        counter.textContent = (count ? index + 1 : 0) + ' / ' + count;
        range.setAttribute('aria-valuetext', 'Saved state ' + counter.textContent);
    }

    function showTimeline(next) {
        timeline.hidden = !next;
        const unchanged = history && next && currentView() === clockView
            && history.revision === next.revision && history.index === next.index && history.count === next.count
            && history.recording === next.recording && history.notice === next.notice;
        history = next;
        if (!next || unchanged) return;
        record.textContent = next.recording ? 'Clear history' : 'Record history';
        record.setAttribute('aria-pressed', String(next.recording));
        record.title = next.recording ? 'Stop recording and discard the saved states'
            : 'Record game saves while paused. Resuming clocks clears the history.';
        for (const item of [back, forward, range, counter]) item.hidden = !next.recording;
        range.max = String(Math.max(0, next.count - 1));
        range.value = String(next.index);
        showIndex(next.index);
        showNotice(next.notice);
        updateHistoryButtons();
    }

    function historyCommand(command) {
        const inputView = currentView();
        if (search || !clockPaused || !history || inputView === undefined || inputView !== clockView) return;
        showNotice();
        send({ ...command, inputView, revision: history.revision });
    }

    function seek(index) {
        if (!history?.recording || !Number.isSafeInteger(index) || index < 0 || index >= history.count) return;
        // Keep the cursor on the displayed image until the host confirms the import.
        range.value = String(history.index);
        showIndex(history.index);
        if (index !== history.index) historyCommand({ type: 'seek_simulation', index });
    }

    record.onclick = () => historyCommand({ type: 'record_simulation', enabled: !history?.recording });
    back.onclick = () => seek(history?.index - 1);
    forward.onclick = () => seek(history?.index + 1);
    range.oninput = () => showIndex(Number(range.value));
    range.onchange = () => seek(Number(range.value));

    function updateWatch(message = '') {
        updateHistoryButtons();
        stepSimulation.disabled = !clockPaused || Boolean(search);
        watchSimulation.hidden = !clockPaused || !watched;
        watchSimulation.textContent = search ? 'Stop' : 'Next change';
        if (watched) watchSimulation.title = search ? 'Stop stepping'
            : 'Step until ' + watched + ' changes (up to ' + searchLimit + ' steps)';
        watchResult.textContent = message;
        watchResult.hidden = !message;
    }

    function clearSearch(message) {
        search = undefined;
        updateWatch(message);
    }

    function stepClock() {
        const inputView = currentView();
        if (!clockPaused || inputView === undefined) return;
        // Only advance the sample that was actually inspected. A manual step or
        // another input may already be ahead of the image decoding in the webview.
        send({ type: 'step_simulation', inputView, expectedSteps: search ? manualSteps : undefined });
    }

    pauseSimulation.onclick = () => {
        const inputView = currentView();
        clearSearch();
        if (inputView !== undefined) send({ type: 'pause_simulation', inputView, paused: !clockPaused });
    };
    stepSimulation.onclick = stepClock;
    watchSimulation.onclick = () => {
        if (search) {
            clearSearch();
        } else if (clockPaused && currentView() !== undefined && watched && previousValues.has(watched)) {
            search = { value: previousValues.get(watched), start: manualSteps };
            updateWatch();
            stepClock();
        }
    };

    function propertyButton(name) {
        const entry = document.createElement('button');
        entry.type = 'button';
        entry.dataset.property = name;
        entry.title = 'Watch ' + name + ' for changes';
        entry.setAttribute('aria-pressed', String(name === watched));
        const label = document.createElement('span');
        label.textContent = name;
        entry.append(label, document.createElement('code'));
        entry.onclick = () => {
            watched = watched === name ? undefined : name;
            clearSearch();
            for (const row of simulationValues.children) {
                row.setAttribute('aria-pressed', String(row.dataset.property === watched));
            }
        };
        return entry;
    }

    function show(state) {
        const inputView = currentView();
        simulationControls.hidden = !state;
        const paused = Boolean(state?.paused);
        showTimeline(paused ? state.timeline : undefined);
        if (!clockPaused && !paused) return;
        pauseSimulation.title = !paused ? 'Pause GameClock, FrameAnimation and Timer'
            : history?.recording ? 'Resume from here and discard the recorded history'
            : 'Resume simulation at the displayed time';
        const reset = !clockPaused || !paused || clockView !== inputView
            || (state.steps < manualSteps && !history?.recording);
        clockPaused = paused;
        if (reset) {
            pauseSimulation.textContent = paused ? 'Resume clocks' : 'Pause clocks';
            simulationState.hidden = !paused;
            stepSimulation.hidden = !paused;
            clockView = inputView;
            previousValues.clear();
            watched = undefined;
            clearSearch();
            simulationValues.replaceChildren();
            if (!paused) return;
        }
        const clocks = state.clocks.map(clock =>
            'Tick ' + clock.tick + ' · ' + clock.rate + ' Hz' + (clock.scale === 1 ? '' : ' × ' + clock.scale));
        const summary = ['Paused', 'Step ' + state.steps, ...clocks].join('   /   ');
        const samples = state.values;
        const rows = simulationValues.children;
        const sameKeys = rows.length === samples.length
            && samples.every(([name], i) => rows[i].dataset.property === name);
        if (!reset && sameKeys && simulationSummary.textContent === summary
            && samples.every(([name, value]) => previousValues.get(name) === value)) return;
        simulationSummary.textContent = summary;
        const advanced = state.steps > manualSteps;
        manualSteps = state.steps;
        // Keep keyboard focus and scroll position while the same properties update.
        if (!sameKeys) simulationValues.replaceChildren(...samples.map(([name]) => propertyButton(name)));
        samples.forEach(([name, value], i) => {
            const entry = simulationValues.children[i];
            const changed = previousValues.has(name) && previousValues.get(name) !== value;
            entry.className = changed ? 'changed' : '';
            if (!sameKeys || changed) {
                entry.dataset.wide = value.length > 24 ? 'full' : name.length + value.length > 19 ? 'pair' : 'single';
                entry.lastElementChild.textContent = value;
            }
        });
        previousValues = new Map(samples);
        if (watched && !previousValues.has(watched)) {
            watched = undefined;
            clearSearch();
        } else if (search && previousValues.get(watched) !== search.value) {
            clearSearch();
        } else if (search && manualSteps - search.start >= searchLimit) {
            clearSearch(watched + ' unchanged after ' + searchLimit + ' steps');
        } else if (search && advanced) {
            stepClock();
        } else if (!watchResult.hidden) {
            updateWatch();
        }
    }

    return { show, showNotice, cancel() { if (search) clearSearch(); } };
}

if (typeof module !== 'undefined') module.exports = { createSimulationControls };
