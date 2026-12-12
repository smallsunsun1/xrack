//! Declarations shared by the compiler, editor, interpreter and reference generator.
//! Attach a declaration at the stable ItemKind definition. Common capabilities
//! and context-sensitive bindings are resolved by xrack-ir.
use crate::{ast::Type, builtins::BuiltinSignature};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Access {
    Binding,
    TwoWay,
    ReadOnly,
}

pub struct PropertyDecl {
    pub name: &'static str,
    pub ty: Type,
    pub access: Access,
}

pub struct EventDecl {
    pub name: &'static str,
    pub parameters: &'static [Type],
    pub labels: &'static [&'static str],
    pub result: Option<Type>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Capability {
    Clock,
    Focusable,
}

pub struct Declaration {
    pub properties: &'static [PropertyDecl],
    pub events: &'static [EventDecl],
    pub methods: &'static [BuiltinSignature],
    pub capabilities: &'static [Capability],
}

impl Declaration {
    pub fn read_only_type(&self, name: &str) -> Option<Type> {
        self.property(name)
            .filter(|p| p.access == Access::ReadOnly)
            .map(|p| p.ty.clone())
    }
    pub fn property(&self, name: &str) -> Option<&PropertyDecl> {
        self.properties.iter().find(|p| p.name == name)
    }
    pub fn event(&self, name: &str) -> Option<&EventDecl> {
        self.events.iter().find(|e| e.name == name)
    }
}

macro_rules! builtin_item {
    ($id:ident, [$($cap:ident),*],
     properties { $($name:literal : $ty:ident => $access:ident),* $(,)? }
     events { $($event:literal ($($label:literal : $param:ident),*) $(-> $result:ident)?),* $(,)? }
     $(methods $methods:expr)? ) => {
        pub static $id: Declaration = Declaration {
            properties: &[$(PropertyDecl {
                name: $name,
                ty: Type::$ty,
                access: Access::$access,
            }),*],
            events: &[$(EventDecl {
                name: $event,
                parameters: &[$(Type::$param),*],
                labels: &[$($label),*],
                result: builtin_item!(@result $($result)?),
            }),*],
            methods: builtin_item!(@methods $($methods)?),
            capabilities: &[$(Capability::$cap),*],
        };
    };
    (@result) => {None};
    (@result $ty:ident) => {Some(Type::$ty)};
    (@methods) => {&[]};
    (@methods $m:expr) => {$m};
}

builtin_item!(DEFAULT, [], properties {} events {});

builtin_item!(PAGE_INDICATOR, [Focusable],
    properties {
        "count": Int => Binding,
        "current-index": Int => TwoWay,
        "current-color": Color => Binding,
        "dot-size": Length => Binding,
        "spacing": Length => Binding,
        "interactive": Bool => Binding,
    }
    events { "changed"("index": Int) }
);

builtin_item!(TIMER, [Clock],
    properties {
        "interval": Int => Binding,
        "running": Bool => TwoWay,
        "repeat": Bool => Binding,
        "triggered-on-start": Bool => Binding,
    }
    events { "triggered"() }
);

builtin_item!(FRAME_ANIMATION, [Clock],
    properties { "running": Bool => TwoWay }
    events { "triggered"("frame-time": Float, "elapsed-time": Float, "current-frame": Int) }
);

builtin_item!(GAME_CLOCK, [Clock],
    properties {
        "running": Bool => TwoWay,
        "steps-per-second": Int => Binding,
        "max-steps-per-frame": Int => Binding,
        "time-scale": Float => Binding,
        "initial-tick": Int => Binding,
        "tick": Int => ReadOnly,
    }
    events { "step"("delta": Float, "elapsed": Float, "tick": Int) }
);

builtin_item!(SHORTCUT, [],
    properties {
        "sequence": String => Binding,
        "sequences": StringList => Binding,
        "enabled": Bool => Binding,
        "visible": Bool => Binding,
        "auto-repeat": Bool => Binding,
        "focus-within": Bool => Binding,
    }
    events { "activated"(), "activated-ambiguously"() }
);

builtin_item!(STACK_PAGE, [],
    properties { "active": Bool => ReadOnly, "stack-index": Int => ReadOnly }
    events {
        "leave-requested"("page": String, "back": Bool) -> Bool,
        "activated"(), "deactivated"(), "removed"(),
    }
);

builtin_item!(STACK_VIEW, [],
    properties {
        "initial-page": String => Binding,
        "transition-duration": Int => Binding,
        "current-page": String => ReadOnly,
        "route-path": StringList => ReadOnly,
        "depth": Int => ReadOnly,
        "can-go-back": Bool => ReadOnly,
    }
    events { "changed"("page": String, "depth": Int) }
    methods STACK_COMMANDS
);

const STACK_COMMANDS: &[BuiltinSignature] = &[
    BuiltinSignature {
        name: "push",
        parameters: &["page: string"],
        result: None,
        documentation: "Opens a named StackPage above the current page.",
    },
    BuiltinSignature {
        name: "pop",
        parameters: &[],
        result: None,
        documentation: "Returns to the previous page if one is available.",
    },
    BuiltinSignature {
        name: "replace",
        parameters: &["page: string"],
        result: None,
        documentation: "Replaces the current page and keeps its predecessors.",
    },
    BuiltinSignature {
        name: "pop-to",
        parameters: &["page: string"],
        result: None,
        documentation: "Returns to a page already in the stack, removing the pages above it.",
    },
    BuiltinSignature {
        name: "reset",
        parameters: &["page: string"],
        result: None,
        documentation: "Makes the named page the only page in the stack.",
    },
    BuiltinSignature {
        name: "push-pages",
        parameters: &["path: [string]"],
        result: None,
        documentation: "Appends a nonempty sequence of page IDs in one navigation.",
    },
    BuiltinSignature {
        name: "reset-to",
        parameters: &["path: [string]"],
        result: None,
        documentation: "Restores a route-path snapshot, ordered from the first page to the active page.",
    },
];
