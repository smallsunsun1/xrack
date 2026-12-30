# .xr language reference

[Back to the project README](../README.md)

Start with the counter below. Use [bindings](#property-bindings-and-callbacks) for derived values, [signals](#typed-signals-and-rust-slots) to notify a host and [repeated rows](models.md#animating-repeated-rows) for dynamic collections. [AnimationSequence](controls.md#animationsequence-and-springcurve) and [RangeGestureHandler](models.md#rangegesturehandler) use ordinary component imports, typed fields and callbacks.

```xr
export component Counter inherits Window {
    in-out property <int> count: 0;
    out property <int> doubled <- root.count * 2;
    callback increment(step: int);
    increment(step) => { root.count += step; }

    width: 320px;
    height: 180px;
    label := Text {
        text <- "Count: " + root.count;
    }
    add := Button {
        text: "Add one";
        clicked() => { root.count += 1; }
    }
}
```

An `.xr` file can define multiple components and use forward references to properties. It supports `int`, `float`, `bool`, `string`, `length`, and `color`, the `px` unit, JSON-style string escapes and Unicode, `#RGB`, `#RGBA`, `#RRGGBB`, and `#RRGGBBAA` colors, comments, parentheses, arithmetic, comparisons, logical operators, and ternary expressions. Write subtraction as `a - b` because identifiers can contain hyphens and `a-b` is a single identifier.

`Math.bit-and(left: int, right: int) -> int` intersects two bit masks. `Math.bit-or(left: int, right: int) -> int` combines them. Both operate on signed 64-bit integers, including the sign bit. The compiler folds constant calls without converting the operands to floating point.

String `+` can concatenate `int`, `float`, and `bool` values. Type checking inserts `xr.stringify` explicitly, and the Rust backend formats the scalar during evaluation.

`root.property` refers to a property of the current component's root. `self.property` refers to a property declared on the current element. `id.property` names a specific element or component instance. Unqualified names are resolved outward from the current element, with callback parameters taking precedence. Child elements can declare properties of their own.

Declare a component in the same file or import it. In `left := Stepper { step <- root.step; }` the parent binds a writable input. The parent can set `in` and `in-out` properties and read public values. The component updates its own `out`, `in-out` and private properties. Each instance owns separate state.

Use `Window` or `ApplicationWindow` as the root of a standalone UI. A visual component can inherit a control such as `Rectangle` or `Button`. Use `Object` for nonvisual services such as a maze generator. The [controls reference](controls.md) describes layout, drawing and input for built-in items.

## Property bindings and callbacks

Use `:` for an initial value. Use `<-` to keep a value in sync with its dependencies. In the counter above, the initial count is zero. Clicking the button changes `count`, and the next read of `doubled` returns twice that new count. Writing `doubled: root.count * 2;` would only take an initial snapshot. A two-way link uses `<->` and requires a writable target.

A property getter evaluates and caches its binding on first read. The runtime records which properties this evaluation actually read. When dependencies change, it marks affected bindings invalid across component relationships and recomputes them on the next read. Switching branches replaces the subscriptions. A property change in a branch that did not run does not invalidate the cache.

Assignments change values in writable storage. Assigning a known equal value does not invalidate dependents. Writable `in` and `in-out` properties expose Rust setters. `out` exposes a public getter, and `private` limits access to the component itself.

A record update uses `..` to take omitted fields from a record of the same type. It evaluates explicit fields in source order, then evaluates the expression after `..` once to construct a new value. In a callback, use this to update fields and write the whole result back to a property.

```xr
rename(new-name) => {
    root.user = User { name: new-name, ..root.user };
}
```

The value given here follows the whole attribute writing rule. `user` shall be declared as written storage. Direct value to `root.user.name` is still not supported.

The normal computation binding, written directly on elements, also uses caches, for example, `Text { text <- "Count: " + root.count; }`. When the pure call is re-registered by Rust, the binding that depends on it will expire. Generates components to reuse clean `Node` snapshots by `Component::render_shared()`.

The `for` built-in element saves the scene and bind cache of each line by location. Custom components can be used as an anonymous duplicate item in an ordinary layout with sub-components or named slots. The example of the component is saved by a model line and the local status of the line is maintained when moving the record. Replaces the list of strings by comparing the used rows, with the same value as the original binding. Embedded `for` tracks dependency, `if` hidden list will wait until it is shown again. In the horizontal, vertical, grid, flow and Flexbox layouts, the duplicate results of the unspecified position are shared with the adjacent sub-items in layout spacing and orbits. A repeat result is arranged vertically when no layout rules exist for general packagings. When repeating the item designation `x` or `y`, the group is placed by coordinates. Normal duplicate items generate up to 4096 rows.

For list properties, `model_<property>()` returns the shared `VecModel<T>`. Use `bind_model_<property>(model)` to attach a live model. Row edits and structural changes notify observers. The regular getter, setter and Rust callback API use `Vec<T>` snapshots. Apply model changes on the UI thread.

```rust
let model = xrack_runtime::VecModel::from(vec!["First row".into(), "Second row".into()]);
ui.bind_model_results(model.clone());
model.set_row(1, "Updated second row".into());
```

Declare a result with `callback score(value: int) -> int;`. The last expression of the handler supplies the return value. Call it as `root.score(4)` or `child.score(4)`. A property binding may call only pure operations.

Use `if`, `else if` and `else` inside a handler. Each condition must yield a `bool` and runs at most once. Only the chosen branch runs. In an expression, use `condition ? yes : no`.

```xr
clicked => {
    if root.can-save {
        root.status = "Saving";
        root.save();
    } else {
        root.status = "Fill in the required fields";
    }
}

refresh => {
    for entry[index] in root.entries {
        root.refresh-row(index, entry);
    }
}
```

`for entry in model { ... }` Run through model snapshots obtained as they enter the cycle. The model additions and deletions in the cycle will immediately update the model, and the current cycle will go through the entries previously obtained. `[index]` Can be omitted, index from zero. The circular source can also be an integer number, for example, `for step in 3 { ... }` binding `0`, `1`, `2`, non-positive number to execute zero times. Synchronization loops through a complete count interval or model snapshot. Cycle variables are readable within the cycle, statements are nested, `pure` retrace limits apply to each branch and cycle.

DSL calls share the same processing logic with Rust `invoke_*()`. Upon registration of Rust `on_*()` closed, the call of the return type returned to the closed package. Pure Retrieval `Fn` closed, and callers are required to ensure that there are no side effects. Element events are distributed by `dispatch(id, event)`.

`callback submitted <-> editor.accepted;` The return of the internal control event or sub-component may be made public as part API. The aliases follow the parameters of the target, the type of return and purity, and call the aliases to the same call as the target. You can also declare a custom callback on a named element. The example of the component can be written `entry := Editor { submitted => { root.save(); } }` and the typed processor can return the result. Lists and grids can read the current model item and index.

An instance handler or a Rust `on_*` registration supplies the callback implementation. A handler on the component declaration runs first. The current implementation supplies the return value. Replacing a pure callback invalidates bindings that depend on it.

<a name="属性初始化与绑定"></a>

### Property initialization and binding

| Syntax | Behavior |
| --- | --- |
| `property <T> name: expression;` | Evaluates the expression once during construction and stores the result. Visibility modifiers such as `in` and `out` determine write access. |
| `property <T> name <- expression;` | Establishes a reactive binding. It evaluates when read and recomputes after a dependency changes. The bound property is read-only. |
| `property <T> name <-> target;` | Establishes a writable alias. Reads and writes go through the link to a target backed by writable storage. |
| `property <T> name;` | Allocates storage initialized to the type's default value. |

The same rules apply inside instances. `Text { text: root.title; }` takes the title at initialization, while `Text { text <- root.title; }` follows changes. Visual initial values in repeaters are evaluated separately when each row is created. Record fields, callback parameter types, and state declarations use colons as delimiters.

For example, the editor retains both the upstream document name and its own draft.

```xr
enum TitleMode { Follow, Custom(string) }

component DocumentEditor inherits Rectangle {
    in property <string> document-title;
    out property <string> live-title <- root.document-title;
    private property <string> draft: root.document-title;

    private property <TitleMode> title-mode: TitleMode::Follow;
    out property <string> display-title <- match root.title-mode {
        Follow => root.document-title,
        Custom(text) => text,
    };

    TextInput { text <-> root.draft; }

    callback rename(string);
    rename(text) => { root.title-mode = TitleMode::Custom(text); }
    callback restore-default();
    restore-default => { root.title-mode = TitleMode::Follow; }
}

export component App inherits Window {
    in-out property <string> title-source: "A";
    DocumentEditor { document-title <- root.title-source; }
}
```

The parent component `"A"` connects to the editor. After Rust calls `app.set_title_source("B".into())`, `live-title` becomes `"B"`, the draft remains `"A"`. If the user explicitly uses `rename("A")` to take over the title, `display-title` keep `"A"` until the latest upstream name is re-created after the call `restore-default()`. The formula property does not have Rust matter, and the one-time initialization attribute does not re-execut the reset method for initialized expressions.

Example `document-title <- root.title-source` is owned by the component that provides input. Even if the receiving end is declared `in-out`, writing from the receiving end cannot replace this binding. Use `<->` when both parties need to share writable storage. An error is also reported when the example is bound in a single direction and written through other aliases stored in the same storage. If the explicit DSL calls back to write this input, the compiler will indicate the location of the call, the writing and the binding. When the conditions are unknown, the writing that may be executed also leads to an error of translation. A clearly unattainable writing branch (for example, `if false` ) does not affect the ability to callback calls.

`in-out` Properties need to be written to store or to write aliases. Use `out property <T> value <- expression;` to publicly calculate the result and `in-out property <T> value: expression;` to declare the initial value to be written.

`TextEdit { text <- root.title-source; }` Displays the upper value continuously, `edited(value)` still reports input and applications can be updated upstream in the event processor. When a stand-alone draft is required, you can bind the text to a one-time initialization attribute. Similarly, the `ScrollView` one-way `content-y <- expression;` retains the calculation binding, `content-y <->` returns the scrolling offset back to the writable properties.

## Local variables, pure functions, and enums

Use `let name = expression;` for an immutable local and `let mut name = expression;` for a local that can be reassigned. An optional annotation such as `let mut total: int = 0;` checks the initializer and subsequent assignments. A nested block can shadow a name. The outer binding becomes visible again on exit. Mutable list locals own a snapshot, so editing one with `Model.append` or `Model.set` preserves the source. A pure function may mutate its own locals.

```xr
component Totals inherits Object {
    pure function subtotal(rows: [int], limit: int) -> int {
        let mut total = 0;
        for value in rows {
            if value < 0 { continue; }
            if value > limit { break; }
            total += value;
        }
        return total;
    }
}
```

`break` and `continue` target the nearest statement loop. `return;` exits a void handler. A typed handler can use `return value;` inside a branch or loop. All reachable paths must supply a result, either through an explicit return or a final expression. A callback registered by the host still supplies the result in place of the DSL fallback.

Use `callback rename(text: string) => { ... }` to declare a callback and its implementation together. Use a `public function` for component-owned logic and a `signal` for notifications with several listeners.

Both attribute formulae and local variable start values are available `if condition { value } else { other-value }`. The condition is `bool` and each branch must produce a type-compatible value. You can pick up `else if`, only the selected branch will ask for value.

```xr
export enum RequestState {
    Idle,
    Ready(string),
    Failed { message: string, retryable: bool },
}

component StatusLine inherits VerticalLayout {
    in property <RequestState> state: RequestState::Idle;
    pure function status-text(value: RequestState) -> string {
        let caption: string = match value {
            Idle => "Waiting",
            Ready(document) => document,
            Failed { message: reason, retryable: _ } => reason,
        };
        "Status " + caption
    }

    Label { text <- root.status-text(root.state); }
    match root.state: {
        Idle => Label { text <- "Ready to start"; },
        Ready(document) => Label { text <- document; },
        Failed { message, retryable: _ } => Label { text <- message; },
    }
}
```

There are named entries that can be imported as attributes, callback parameters or recorded fields. The default is the first, and the payload field uses the respective default values. Construct values with `RequestState::Idle`, `RequestState::Ready("Result")` or `RequestState::Failed { message: "Failed", retryable: true }`. AOT produces the original Rust `enum` for the host, the attribute and the callback directly using the type of generation.

Both `match` require a list of all variants and only once each. Disables each load field by the shape of the declaration, with the use of `_` ignores the field or gives a local aliases to the life name. The binding is only visible in that branch and read-only. The expression is only for the selected result, and the tree form shows the elements of the selected branch.

The dynamic host transmits a list of entries `discriminant` by the same name. The variable number starts at zero. Only load fields of the selected variable are carried using `_0`, `_1` and other keys. The interpreter will reject the value of the invalid serial number, the missing or redundant field and the type error.

## Nonvisual objects and private functions

Use `inherits Object` for independent state without a child slot in the visual tree. Declare a named instance such as `store := Store {}` outside repeated and conditional views. An object can own properties, callbacks, functions, named child objects and timers. Instances can bind public inputs and handle callbacks. The enclosing component owns each instance.

```xr
component Store inherits Object {
    out property <int> count;
    private function add(n: int) { root.count += n; }
    private pure function positive(n: int) -> bool { n > 0 }
    callback increment(n: int) => {
        if root.positive(n) { root.add(n); }
    }
}

export component Dashboard inherits Window {
    left := Store {}
    right := Store {}
    add := Button { text <- "Left " + left.count; clicked => { left.increment(1); } }
}
```

Private functions are callable inside their component. The editor and host API expose public members. A `private pure function` can be called in a binding. Use `private function` for a helper that writes state.

## Generic declarations and collections

A file can declare type aliases and specialize structs, enums and components. Use explicit type arguments when constructing a value or an instance. The compiler checks each concrete specialization and shares it between uses in that file. Export concrete components for clients in other files.

```xr
type Score = int;
struct Entry<T> { label: string, value: T }
component Holder<T> inherits Object { in-out property <T> value; }

component Scores inherits Object {
    best := Holder<Score> { value: 42; }
    scores := Map<string, Score> {}
    players := Set<string> {}
    weights := List<float> {}
    out property <Score> current <- match scores.get("Ada") {
        Some(value) => value, None => 0,
    };
    callback record() => {
        players.insert("Ada");
        scores.set("Ada", best.value);
        weights.append(1.5);
    }
}
```

`Option<T>` has `None` and `Some(T)`. `Result<T, E>` has `Ok(T)` and `Err(E)`. Use constructors such as `Option<int>::Some(3)` or `Result<int, string>::Err("invalid")` and handle every variant with `match`.

All three collection objects expose `count: int` and `clear()`. `List<T>` supports `append(value)`, `set(index, value)`, `remove(index)` and `get(index) -> Option<T>`. `Map<K, V>` supports `set(key, value)`, `get(key) -> Option<V>`, `contains(key)` and `remove(key)`. `Set<T>` supports `contains(value)`, `insert(value)` and `remove(value)`. Map keys and set values require equality. The current implementation uses linear scans and preserves insertion order.

## Component observations and functions

A window session delivers `mounted` when it first commits an instance, `activated` when the instance becomes visible, and `unmounted` when it leaves the committed tree or the session ends. An initially visible instance receives both mount and activation. `changed query(old, new)` observes the committed value of a declared property. The first sample establishes a baseline. Repeated writes before a commit produce one notification with the previous and current values. Bindings stay lazy except for the properties explicitly observed.

### Functions and host callbacks

A `function` or `public function` has a fixed implementation. A parent can call it, and Rust can use the generated `invoke_*` method. Use `private function` for internal helpers. A `callback` accepts an implementation from a parent or the host. Existing synchronous callback bodies, aliases, and registered handlers keep their execution order. Use `public pure function` for a fixed calculation. The existing `pure function` shorthand retains its callback compatibility.

### Typed signals and Rust slots

Use a signal when independent listeners should receive every occurrence of an event. A callback gives one implementation responsibility for a request, including any return value. A signal has no return value. Use a property binding for current state and `changed` to compare values at frame commits. Two emissions before a commit still deliver two events.

```xr
export component Health inherits Object {
    out property <int> hp: 10;
    signal damaged(amount: int);
    signal defeated();

    public function hit(amount: int) {
        if amount <= 0 || root.hp == 0 { return; }
        let loss = Math.min(root.hp, amount);
        root.hp -= loss;
        root.damaged.emit(loss);
        if root.hp == 0 { root.defeated.emit(); }
    }
}

export component Battle inherits Window {
    out property <int> hits;
    out property <int> damage;
    signal hit-recorded(amount: int);

    player := Health {
        damaged(amount) => { root.hits += 1; }
    }
    on player.damaged(amount) => {
        root.damage += amount;
        root.hit-recorded.emit(amount);
    }

    attack := Button {
        text <- "Hit " + player.hp;
        clicked => { player.hit(2); }
    }
}
```

In XRack source, only the declaring component can call `root.name.emit(...)`. The compiler checks argument types and arity. Emission is an effect and is forbidden in bindings and pure functions. A signal cannot be aliased through `<->`. To expose a child's event, declare a signal on the parent and explicitly forward it as in `Battle`.

Use `on root.name(...)` for local slots. Use `on id.name(...)` at component scope for a named, statically addressed component. Inside a repeated instance use the inline handler so that the slot belongs to that instance. Handlers have independent local variables. Returning from one handler leaves the others active.

Delivery is synchronous on the UI thread. The emitter's own handlers run first, followed by instance handlers in source order and then Rust slots in connection order. Commit the state before emitting. A newly added connection starts with the next emission. Disconnecting a listener that has not yet run skips it. Nested delivery to another signal is allowed. Recursive delivery to the same signal is rejected and logged. Schedule intentional follow-up work in the next game tick.

```rust
use std::{cell::Cell, rc::Rc};

struct Statistics(Cell<i64>);
impl Statistics {
    fn record(&self, loss: &i64) {
        self.0.set(self.0.get() + *loss);
    }
}

let mut health = Health::new();
let stats = Rc::new(Statistics(Cell::new(0)));
let connection = health.damaged().connect_weak(
    Rc::downgrade(&stats), Statistics::record,
);
let _finish = health.defeated().connect_once(|()| println!("Game over"));
health.invoke_hit(2);
assert_eq!(stats.0.get(), 2);
connection.disconnect();
```

The generated accessor returns a subscribe-only `SignalReceiver<T>`. A slot receives `&()` for zero parameters, `&T` for one and a borrowed tuple in declaration order for several. Keep the returned `Connection` alive. Dropping it or calling `disconnect()` removes the slot. Use `connect` for an ordinary closure, `connect_once` for one event, `connect_weak` for a method on an `Rc` owner and `connect_component(other.as_weak(), ...)` for an XRack component. Avoid capturing the sender strongly in its own slots. Worker threads can use `WeakComponent::upgrade_in_event_loop` to call a public method on the owning thread.

Rust code can create its own `Signal<T>`, share a receiver with `receiver()` and call `emit(&event)`. Recursive emission returns `SignalError::Reentrant`. The interpreter exposes `instance.connect("damaged", |args| { ... })` with checked `Value` arguments. Connections on a `ReloadableInstance` follow compatible replacements. Changes to the event signature or a nested payload schema require rebuilding the host.

#### Sending a signal from Rust

A Rust host holding a component can emit that component's declared root signals. For example, an engine can deliver elapsed simulation time to an XRack object.

```xr
export component ActorLogic inherits Object {
    signal second(seconds: int);
    out property <int> elapsed;
    on root.second(value) => { root.elapsed = value; }
}
```

```rust
let mut actor = ActorLogic::new();
let connection = actor.second().connect(|value| println!("{value}"));
actor.emit_second(3);
assert_eq!(actor.get_elapsed(), 3);
connection.disconnect();
```

AOT and live Rust bindings generate `emit_<rust_name>` with one typed argument per signal parameter. With zero parameters use `actor.emit_ready()`. A declared signal accessor takes precedence over a new emitter of the same name. The generator appends underscores to the emitter until the name is free. For example, with both `ping` and `emit-ping`, call `emit_ping_()` to send `ping`. Pass a `SignalReceiver<T>` to consumers who should only subscribe.

For an interpreter `Instance` or `ReloadableInstance`, call `instance.emit_signal("second", &[xrack_runtime::Value::Int(3)])?`. The host checks the root member and payload before delivery. Calling `invoke` on a signal, sending to a child by path, or sending to a function fails. The same local slots, Rust connections, delivery order and recursion guard apply to emissions from both Rust and XRack. Emitting a signal does not invoke any public method that normally changes state before emitting it. Call the method when that state transition is required.

### Scene lifetime and asset budgets

A Rust host can keep several connections and resource handles in a single `xrack_runtime::SceneScope`. Keep the scope with the mounted scene or actor. Clear it before assigning a pooled slot to a new occupant. Its old `SceneToken` becomes invalid before the subscriptions and leases are released.

```rust
let mut scene = xrack_runtime::SceneScope::new();
scene.keep(health.damaged().connect(|loss| println!("Damage {loss}")));
let token = scene.token();
scene.clear();
assert!(!token.is_alive());
```

`xrack_assets::AssetPool::new(bytes, workers)` reserves a caller-specified byte charge before starting a background load. Call `poll()` on the UI thread, obtain the shared asset with `get()`, then keep its lease with `scene.retain(lease)`. Requests for the same key share the first request's job and scene lifetime. When that owner expires, poll to discard the result, then retry from the new scene. Retained leases prevent eviction. `trim()` releases all idle entries. Monitor resident, pinned and in-flight charges with `usage()`. The pool accounts for application-defined CPU costs. GPU texture and layer limits are separate.


## Container components and shared state

The component can be inserted by specifying `@children` the location where the square element is to be called. When omitting the tag, the square element is added to the root of the component. Each component has at most one mark, which must be in the static element level. The inserted element is configured according to the actual container and the attribute reference and callback still uses the role area of the caller.

```xr
component Panel inherits VerticalLayout {
    Label { text <- "Settings"; }
    VerticalLayout {
        spacing <- 8px;
        @children
    }
}

export global Session {
    in-out property <string> user-name: "Guest";
}

export component App inherits Window {
    Panel { Label { text <- Session.user-name; } }
}
```

A `global` declares shared properties, callbacks, functions and signals. A window and its descendants share one instance per global. A second window created from the same component has its own state. Use a normal `import` to refer to an exported global from another file. Globals have no standalone constructor and do not appear in the preview's window list.

Rust AOT and Live hosts both expose exported globals through the owning component.

```rust
let mut session = ui.global_Session();
session.set_user_name("Ada".into());
assert_eq!(ui.global_Session().get_user_name(), "Ada");
```

With the interpreter API, call `instance.global("Session")?` and use the returned instance's property and callback methods. In Live mode, keep the generated handle when an asynchronous task needs to update the latest accepted UI. See [shared state during mobile development](mobile.md#share-state-across-pages).

## View control flow

`if condition { ... } else { ... }` You can select a group of sub-elements. The elements in a block are included in the layout of the parent packaging in the order in which they are declared. Could omit `else` or connect `else if`.

`for row[index] in model { ... }` You can declare multiple elements for each line. Multi-element line templates use vertical layout by default. You can specify a single-line layout by placing a single `HorizontalLayout` or other layout in the block. Both `row` and `index` can be read in the binding and echoing of rows, with an index starting from scratch. The old modular sketches `if condition: Element { ... }` and `for row in model: Element { ... }` are also available.

```xr
export component ResultsList inherits Window {
    in-out property <bool> expanded: false;
    in property <[string]> rows: ["Alpha", "Beta"];
    callback toggle() => { root.expanded = !root.expanded; }

    VerticalLayout {
        toggle-button := Button {
            text <- if root.expanded { "Collapse" } else { "Expand" };
            clicked => { root.toggle(); }
        }
        if root.expanded {
            Text { text <- "Search results"; }
            for row[index] in root.rows {
                Text { text <- "Result " + index; }
                Text { text <- row; }
            }
        } else {
            Text { text <- "Results collapsed"; }
        }
    }
}
```

## Slots

Nams the slot with a `@slot(toolbar)` declaration and provides content in the component example `slot toolbar { ... }`. Named slots can be used at the same time as `@children`. Each named slot can be filled once and it is empty when omitted. Repeats the template to pass the line and index around to the slot as parameters.

```xr
component Results inherits VerticalLayout {
    in property <[string]> rows;
    @slot(toolbar);
    for row[index] in root.rows : VerticalLayout {
        @slot(row, row, index);
    }
}

export component ResultsDemo inherits Window {
    Results {
        rows <- ["Alpha", "Beta"];
        slot toolbar { Text { text <- "Results"; } }
        slot row(item, position) {
            Text { text <- position + " " + item; }
        }
    }
}
```

Fills follow the caller 's `root`, element ID and callback fields. The slot parameter extrapolates the type based on a duplicate model from the statement, and the number of parameters must match the mark.

## Built-in functions and values

Built-in functions use namespaces such as `Math`, `Strings`, `Model`, `Colors`, `Dates`, `Times`, `I18n`, `System` and `Log`. Special syntax such as `@tr` and `@image-url` uses `@`. A control ID in the same scope takes precedence over a built-in namespace.

- **Math** preserves units of values `min`, `max`, `clamp`, `abs` and `mod` and the integer and floating point numbers can be used to mix. `clamp` Exchanges upside down borders. `mod` Calculates the balance of the Euclid, with a division of zero hours integer result of 0 and other values of NN. `round`, `floor` and `ceil` returns the integer number and saturates when it exceeds the integer range. `round` Round at the midpoint away from zero.
- **Math** also provides `sign`, `sqrt`, `pow`, `exp`, `ln`, `log`, `hypot`, `is-finite`, and `pi`, `tau`, `e`. Triangular functions `sin`, `cos`, `tan` and counter-triangular functions `asin`, `acos`, `atan`, `atan2` are angles expressed in radians. Convert with `Math.to-radians(90)` and `Math.to-degrees(angle)`. `Math.atan2(y, x)` Returns an angle by coordinates.
- **Strings** provides `trim`, `is-empty`, `contains`, `starts-with`, `ends-with`, `replace-all`, `lowercase`, `uppercase` and `character-count`. Character count is calculated on the Unicode vocabulary, for example, `"👩‍💻"` for a character. `is-int`, `is-float` check the trimmed digital string. `Strings.to-float(input, 0.0)` and `Strings.to-int(input, 0)` return the default value when the resolution failed. The decimal separator is used `.`.
- **Strings.split(text, separator)** returns `[string]`, preserving empty fields between adjacent separators. An empty separator returns the original string as one field. `Strings.join(fields, separator)` combines fields and tracks changes to the model.
- **Strings.to-markdown(value)** exports a styled value to Markdown. It emits ordinary headings, emphasis, links, lists and simple pipe tables where the same annotations can be recovered. Complex formatting uses escaped HTML blocks. Inline images contribute their descriptions.
- **Strings.to-html(value)** converts a `styled-text` value to a portable HTML fragment. Use `Strings.to-html(editor.get-formatted-text(start, end))` for a committed selection. Text and attribute values are escaped. Inline marks, RGB foreground and background colors and links using HTTP, HTTPS, mailto or local fragments survive. Other destinations become plain labels. No file, application action or external image is emitted.
- **Strings.from-markdown(text)** and **Strings.from-html(text)** parse supported markup, including pipe tables and HTML tables with non-overlapping row and column spans. The return type is `styled-text`. Quotations, dividers and lists are structural data. Image references use descriptions and never load a resource. Preview ignores unsupported decorations and preserves independent valid blocks when a neighboring block is incomplete. If no safe block boundary can be found, the input remains literal. The compiler checks `@markdown("literal")` at build time.
- Lists in markup retain membership, depth, initial numbers and task state as paragraph metadata. Their markers take no editable bytes. See [paragraphs, lists and inline content](controls.md#paragraphs-lists-and-inline-content).
- **Strings.inline-image(source, description, width, height)** takes an `image`, a string and two lengths. It constructs a styled value containing one inline object. **Strings.table(rows, columns)** accepts two positive integers and constructs a styled grid. Insert either value with `insert-formatted-text` on a writable styled editor.
- **Strings.plain-text(value)** returns the editing string, including U+FFFC for each inline image. **Strings.text-with-alternatives(value)** returns a readable copy with image descriptions. **Strings.to-html(value)** emits escaped HTML with character styles, supported paragraph properties, lists, tables and portable links. Image descriptions replace image data. See [rich text commands](controls.md#editing-a-styled-value).
- **Strings.format** The template is a string font. `{}` Consumes the string, integer, floating point number, boolean value, date or time parameter in order. `{{` and `}}` represent large brackets in fonts. `Strings.format("{:.2}", value)` Output two decimals with precision of 0 to 20.
- **Model** for `count` and `is-empty` to track the number of lines of the model. Modifying the contents of existing rows will keep the line bound cache. `Model.at(root.rows, index, fallback)` Click on a zero-start index line to require the default expression only if the index crosses. The default type must be consistent with the model line.
- **Model lambdas** accept one row parameter and a pure expression. `Model.filter(rows, row => row.active)` preserves the matching row keys. `Model.any` and `Model.all` short-circuit. `Model.find-index` returns the first matching index or −1. `Model.find` returns the first matching row or the row type's default. `Model.sum(rows, row => row.quantity * row.price)` accumulates integers, floats or lengths in row order. Empty inputs produce false for `any`, true for `all`, and zero for `sum`.
- **Model.filter(model, "field", query)** Filters the records by a constant string path, ignores the case, and removes blanks on both ends of the query. **Model.sort-by(model, "field", descending)** Stable integer by constant integer or string field. The two returns a bound, combustible read-only model that maintains the key of the source line. Recalculates the projection when the source data or query changes and edits for application to the source model. **Model.lookup(model, "field", key)** Matches the path of the constant string accurately with the key, to distinguish case and to maintain the line order. Key index is shared on the same model. When only other keys are modified, the currently found binding can continue to re-use the existing projection.
- **Model.sum-prefix(model, "field", end, sign)** returns `float` the value field of a line index smaller than `end` in the log model. Fields use constant paths to support nesting `int` or `float` fields separated by points. Positive `sign` only adds positive, negative only adds negative, 0 adds all limits. The index starts at zero, returns 0 between spaces, and binds to follow the line of request and reconciliation.
- **Model.min-field(model, "field", fallback)** and **Model.max-field(model, "field", fallback)** the minimum and maximum values of the limited value field, returns the default value when no matching item exists. Extremes and `sum-prefix` can be compared with `rows[].field` through a list of embedded records, and extremes can also be compared with `rows[]` the number of lines. **Model.nearest-index(model, "field", target)** returns the first line index of the number closest to the target. **Model.index-of(model, "field", key)** returns a first line index that fully matches the string field. Index returns `-1` when it is not matched, starting from zero.
- **Model** `append(model, value)`, `insert(model, index, value)`, `set(model, index, value)`, `remove(model, index)`, `move(model, from, to)` and `clear(model)` can edit the model in a by-effect callback. The first parameter must be a written list attribute, and the line value must match the type of element in the list. The index starts from zero, `insert` accepts the current number of rows as an additional position, `move` with the goal of moving the index after the line. Invalid index ignores.
- **Colors** provides `rgb`, `rgba`, `with-alpha` and `mix`, for example, `Colors.rgba(30, 120, 200, 75%)`. The RGB channel is limited to 0 to 255 and the transparency and mixing coefficient is limited to 0 to 1. `mix` Linear interpolation values for four channels of RGBA.
- **I18n.locale()** returns the language identification for consultation, for example, `"fr"`. Call will track UI language changes. Use default language matching language or language package when using a Fluent language package. Returns the language(s) that is either the preferred language to be used in a visible selection or the preferred language of the system when there is no language package, both of which returns `"und"` when they are missing. Word translation `@tr`.

### Application lifecycle

`Window.application-state` is a read-only `ApplicationState` for the host of the current page. Its values are `ApplicationState.active`, `ApplicationState.inactive`, and `ApplicationState.background`. On Android, it follows the hosting Activity. On iOS, it follows the UIWindowScene, or the application when there is no scene. `window-active` remains the property for the individual window's input focus.

Use `application-state-changed(state)` on the component's root `Window` to react on the UI thread. The property already contains the new state when the handler starts. Mounting a page seeds the current value, and subsequent transitions deliver the handler even when there is no frame to render. Desktop windows and previews start with `ApplicationState.active`. [Refresh-on-return example](../examples/mobile-lifecycle/README.md)

### Window geometry

A root `Window` or `ApplicationWindow` exposes these reactive, read-only properties in logical pixels. Bind custom controls to the current viewport and keyboard overlap.

| Properties | Meaning |
| --- | --- |
| `content-width`, `content-height` | Size inside the host's applied insets, before padding declared in `.xr`. A docked keyboard reduces this size. |
| `safe-area-left`, `safe-area-top`, `safe-area-right`, `safe-area-bottom` | The view's system-bar and cutout insets. |
| `keyboard-visible` | True when the host reports software keyboard overlap with this view. |
| `keyboard-x`, `keyboard-y`, `keyboard-width`, `keyboard-height` | The reported occlusion rectangle relative to this view's top-left corner. The four lengths are zero when the keyboard is clear of the view. |

```xr
export component SearchWindow inherits Window {
    LineEdit {
        anchor-top: parent.top;
        anchor-left: parent.left;
        anchor-right: parent.right;
    }
    Label {
        anchor-bottom: parent.bottom;
        text <- root.keyboard-visible ? "Editing" : "Ready";
    }
}
```

Anchors and layout containers already use the inset viewport. Use the properties to choose layouts and respond to a floating keyboard. Embedded views receive the portion of the overlap within their own bounds.

### System appearance

Use these reactive functions in custom controls and theme bindings. Android and iOS update their values as the native window or embedded view receives new preferences.

| Function | Value |
| --- | --- |
| `System.color-scheme()` | `ColorScheme.light` or `ColorScheme.dark`. Defaults to `ColorScheme.system` until the host supplies an appearance. |
| `System.layout-direction()` | The host's `LayoutDirection`. Defaults to `LayoutDirection.left-to-right`. |
| `System.increased-contrast()` | Whether the host requests higher contrast. Defaults to `false`. |
| `System.reduce-motion()` | Whether the host requests reduced motion. Defaults to `false`. |

```xr
Rectangle {
    background <- System.color-scheme() == ColorScheme.dark ? #213e5b : #dbeafe;
    border-width <- System.increased-contrast() ? 2px : 0px;
}
```

The functions describe the host's preferences. An explicit window `color-scheme` or item `layout-direction` applies to that window or item. In headless Rust tests, use `SystemAppearanceContext` to supply preferences. [Mobile appearance example](../examples/mobile-appearance/README.md)

<a name="二维点向量和变换"></a>

### 2D points, vectors and transformations

`point2d` denotes position, `vector2d` denotes an offset. Constructed with `Point2D.new(x, y)` and `Vector2D.new(x, y)` coordinates for logical pixel length, read `.x` and `.y`. Both types of default value are zero. Integer scaling factors and angles can be raised to `float` according to the existing value rule.

| Methodology | Behaviour |
|---|---|
| `Transform2D.identity()` | Unit transformation, also `transform2d` default value |
| `Transform2D.translation(x, y)` | Move 2 lengths horizontally |
| `Transform2D.rotation(degrees)` | Rotate it by clockwise angle |
| `Transform2D.scale(x, y)` | Zoom two axes. Negative values mirror. |
| `Transform2D.compose(first, second)` | Apply the first transformation first, then the second. |
| `Transform2D.around(transform, point)` | Apply changes around a given point |
| `Transform2D.map-point(transform, point)` | Map position, including offset |
| `Transform2D.map-vector(transform, vector)` | Map offset, use linear portion |
| `Transform2D.unmap-direction(transform, vector)` | Moves the unit direction in a local coordinate, and ignores the homogenization. Zero returns zero, returns non-limited if the direction is not available |
| `Transform2D.is-invertible(transform)` | Check if the complete anti-format and its homogeneity can be expressed in limited values |
| `Transform2D.is-nonsingular(transform)` | Check for limited variations to retain two dimensions and allow the coefficient of the reverse matrix to exceed the floating point range |

```xr
export component TransformExample inherits Window {
    in-out property <float> angle: 30;
    property <transform2d> tilt <- Transform2D.around(
        Transform2D.rotation(root.angle),
        Point2D.new(40px, 20px),
    );

    Rectangle {
        x <- 12px; y <- 12px;
        width <- 80px; height <- 40px;
        background <- #378ac8;
        transform <- root.tilt;
    }
}
```

`transform` Use the local coordinates of the original point at the top left corner of the node and apply after the existing variations `transform-rotation`, `transform-scale`, and axle-by-axis scaling and the original point properties. The transformation occurs after the layout has been completed, and the same results are used for drawing, tailoring and hit testing. MLIR folds a limited number of constant geometric calculations with a visible combination of constant transformations and eliminates unit transformations in a combination. Dynamic combinations keep the order of the source code.

### Layer Cache

`cache-rendering-hint` is the Boolean attribute of the visual element, which is closed by default. When enabled, the renderer will draw a stable subtree into the texture. An element `x`, `y` and `opacity` can be directly synthesized when the texture changes. A fully visible tip layer can also cache a static normal button. button, press or get focus, the renderer draws the current state directly.

```xr
Rectangle {
    x <- root.card-x;
    width <- 160px;
    height <- 80px;
    background <- #263854;
    cache-rendering-hint <- true;
    Text { text <- "Status overview"; color <- #ffffff; }
}
```

Cache-use window layer budget. When the content or size changes, the renderinger updates the layer or draws directly. When a complete cache layer passes through a rectangular view of the border of the device pixels, texture can be repeated and visible parts can be synthesized. Axle-matched round-angle viewing allows for the cache of its own cut-off coverage, which can be applied to the image layer when synthesized. Subpixels are moved using double-linear sampling, with text and edge pixel coverings that may differ from re-breeding. The original elemental tree continues to be used for layout, hit testing and accessibility.

### Calendar date operations

- `Dates.is-valid(date)` checks whether a Gregorian date exists. Years range from 1 to 9999. February 29 is invalid in 1900 and valid in 2000.
- `Dates.add-days(date, days, fallback)` Add less natural days. Offsets may be negative, and inter-monthly, inter-annual and peri-day calculations are based on calendars.
- `Dates.add-months(date, months, fallback)` Add the full month less and keep the original date as far as possible. The target month does not correspond to the last day of the target month, e.g. 31 January 2024 plus one month to 29 February.
- `Dates.weekday(date)` returns the number of 1 to 7 on Monday. Invalid date returns 0.

- `Dates.parse-iso(text, fallback)` Parsing ASCII `YYYY-MM-DD` dates. Only input incomplete, format error or date does not exist `fallback`.
- `Dates.is-selectable(date, minimum, maximum, disabled-weekdays, disabled-dates)` Checks date upper and lower limits, disabled week and suspended date of the same calendar control.
- `Dates.months(from, to)` returns `[Date]` the first day of the month to overwhelm a given closed area. Invalid date or starting point returns an empty model later than the end.
- `Dates.month-index(from, to, date)` Finds a zero-based index in the above model for the month to which the date belongs, and returns `-1` when the date is invalid or the month is out of range.

Add or subtract when invalid input or result exceeds the range of the year and returns `fallback`.

`Times.parse-iso(text, fallback)` and `Times.is-valid-iso(text)` accept ASCII `HH:mm` or `HH:mm:ss` and resolve it to zero when it is omitted. Only ask for value `fallback` when parsing failed. `Times.format-iso(time, show-seconds)` returns the 24-hour text after filling in zero. `Times.in-range(time, minimum, maximum)` There is no optional time available for the examination closed-room starting at a later point than at the end.

```xr
in property <Date> selected: Date { year: 2024, month: 1, day: 31 };
out property <Date> next-month <- Dates.add-months(root.selected, 1, root.selected);
out property <int> weekday <- Dates.weekday(root.next-month);
```

### Localized Numbers

`I18n.format-number(value, decimals)` Formats integers or floating point numbers into numbers in the current language, using numerical fonts, decimal separator and grouping. Decimals are limited to 0 to 20, and integers retain full accuracy before formatting.

`I18n.parse-number(text, fallback)` returns the floating point number and accepts the decimal and grouping symbols for the current area. Group position error, non-limited values and other invalid input returns `fallback`. For example, the French interface input `"1,5"` will get `1.5`.

```xr
in-out property <string> amount-input;
out property <float> amount <- I18n.parse-number(root.amount-input, 0.0);
out property <string> amount-display <- I18n.format-number(root.amount, 2);
```

Both functions will be refreshed with UI language. Numbers apply the requested area rules, for example, `fr-CA`, even if the translation notes are back to `fr`. Use the default language of the Fluent directory when no language is set, use the ICU root language environment when there is no directory. Text for machines can continue using fixed syntax `Strings.format` and `Strings.to-float`.

## Debug UI logic

In event processor and side-effect callback, you can specify a level `Log.write(LogLevel.info, message)` or call directly `Log.trace(message)`, `Log.debug(message)`, `Log.info(message)`, `Log.warn(message)` and `Log.error(message)`. Message is a string expression. Level is `LogLevel` the number count value, which can be derived from properties or logarithms.

```text
clicked => {
    Log.debug(Strings.format("before: {}", root.count));
    root.count += 1;
    Log.write(LogLevel.info, Strings.format("after: {}", root.count));
}
```

Both the generated Rust and the interpreter send `xrack::ui` a `tracing` event with a component name, file and row number. VS Code previews all levels to **XRack Preview** output panel in real time. Independent Rust uses its own `tracing` subscriber to receive and filter these events.

## Game resources

A local [game catalog](game-kits.md#resource-definitions-and-namespaces) named `kit.json` exports `GameData` and typed records. Use `import { GameData } from "kit.json";` and read `GameData.warden.ability.cooldown-ms` in a binding. The ordered list `GameData.warden.abilities` contains typed skill records, including range, mana cost, recovery and the ordered `effects` list. Read `ability.attack.socket`, `ability.attack.hit-frame`, `ability.attack.combo-next` and `ability.attack.samples` for [melee tracks](game-kits.md#connect-a-melee-attack-to-an-animation). The sample fields `grip`, `tip` and `root-offset` use world units. Read `ability.delivery.projectile-speed`, `ability.delivery.tick-damage` and `behavior.navigate` on the typed records. Durations in these records use milliseconds. The first entry is also available as `ability`. See [combat resources and actor signals](game-kits.md#give-an-enemy-skills-and-a-territory) for targeting and timing. The file is a declared source dependency. Resource keys must form XR identifiers after replacing dots with underscores. The fixed-step helpers `Native.game-ticks(milliseconds, rate)`, `Native.game-remaining(ticks, elapsed)` and `Native.game-ready(enabled, remaining)` share the Rust gameplay implementation. Author time in milliseconds or seconds and convert at the simulation boundary.

## Text resources

`@text-file("levels/relay.xrstage")` returns the UTF-8 file content, type `string`, and maintains a line break. Paths follow the same rule when importing components relative to the `.xr` file in which the expression is written. Bazel states in `xr_ui_library` `assets` that Cargo build will track file changes. The compiler will embed the contents in Rust AOT and export MLIR, and the program after release will read the embedded string directly.

Fills the path in VS Code and jumps to a text file. Marker Workshop loads the initial level with text resources, then validates the plot and tags with `TileStageCodec`. [Example of level](../examples/beacon-relay/marker-workshop.xr)

## Localize the UI

In the entry `.xr` file, use `translations` to declare the list of Fluent language packages and `@tr` to bind the entire sentence file. The list is shared between the entry file and the component it imports. Parameters can pass strings, integers and floating point numbers, and Fluent handles placeholders and complex numbers in the current language.

```text
translations "i18n/catalog.toml";

export component Counter inherits Window {
    in-out property <int> count: 0;
    Text { text <- @tr("counter-count", count: root.count); }
}
```

The list `default` specifies the default language, `[locales]` maps the language identifier to the `.ftl` path of the relative list. For example `en-US = "en-US.ftl"` and `zh-CN = "zh-CN.ftl"`. The Chinese language package can be written `counter-count = Count: { $count }`. Compilers check the words in the default language and the parameters cited in the translation. When other languages are missing a note, the article returns to the default language.

Bazel `xr_ui_library` uses `assets` to declare a list and all language files. Cargo uses `xrackc --cargo` to track these inputs, and the language package is embedded with the generation code. Desktop host `Desktop::set_locale("zh-CN")` updates open windows and trays. Android and iOS apply the default system language preference, or you can use the same interface to specify the applicable language. [Move End Usage](mobile.md#app-language) No window rendering can also be shared by `new_with_locale(context)` generating the component `LocaleContext` and then called `context.set_locale("zh-CN")`.

Run `bazel run //examples/tray:tray`, open the count window in the tray menu and use the **Language** submenu to switch to Chinese English. The window title, the count file, the tray menu and the hint text will be updated and the already counted will be kept. The Chinese package intentionally omits the window hint to facilitate the lookback of the note.
