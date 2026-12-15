//! Reactive tree transitions for Rust and XR. Nested Rust trees apply the
//! rule immediately. Flat XR plans precompute both continuations per leaf,
//! so pausing to ask the host about a condition needs no recursion or stack.
pub use crate::world::BehaviorStatus as Outcome;
use crate::world::*;
use ControlFlow::{Break, Continue};
use Outcome::*;
use std::{collections::HashSet, ops::ControlFlow};

pub enum Behavior<A> {
    Leaf(A),
    Sequence(Vec<Self>),
    Selector(Vec<Self>),
    Invert(Box<Self>),
}
#[derive(Clone, Copy)]
enum Kind {
    Sequence,
    Selector,
    Invert,
    Leaf,
}

impl Kind {
    #[inline]
    fn initial(self) -> Outcome {
        if matches!(self, Self::Sequence) {
            Success
        } else {
            Failure
        }
    }
    #[inline]
    fn resolve(self, status: Outcome) -> ControlFlow<Outcome> {
        match (self, status) {
            (Self::Sequence, Success) | (Self::Selector, Failure) => Continue(()),
            (Self::Invert, Success) => Break(Failure),
            (Self::Invert, Failure) => Break(Success),
            _ => Break(status),
        }
    }
    #[inline]
    fn evaluate<A>(
        self,
        children: &[Behavior<A>],
        leaf: &mut impl FnMut(&A) -> Outcome,
    ) -> Outcome {
        for child in children {
            if let Break(status) = self.resolve(child.visit(leaf)) {
                return status;
            }
        }
        self.initial()
    }
}
impl<A> Behavior<A> {
    pub fn tick(&self, mut evaluate: impl FnMut(&A) -> Outcome) -> Outcome {
        self.visit(&mut evaluate)
    }
    fn visit(&self, f: &mut impl FnMut(&A) -> Outcome) -> Outcome {
        match self {
            Self::Leaf(a) => f(a),
            Self::Sequence(c) => Kind::Sequence.evaluate(c, f),
            Self::Selector(c) => Kind::Selector.evaluate(c, f),
            Self::Invert(c) => Kind::Invert.evaluate(std::slice::from_ref(c), f),
        }
    }
}

struct Node {
    kind: Kind,
    children: Vec<usize>,
}
#[derive(Clone, Copy)]
enum Step {
    Finish(Outcome),
    Leaf(usize),
}
#[derive(Clone, Copy)]
struct Exits {
    success: Step,
    failure: Step,
}
impl Exits {
    fn follow(self, result: Outcome) -> Step {
        match result {
            Success => self.success,
            Failure => self.failure,
            Running => Step::Finish(Running),
        }
    }
}
#[derive(Default)]
pub struct Tree {
    first: Option<usize>,
    waiting: Option<usize>,
    jumps: Vec<Exits>,
}

pub fn compile(tree: &mut Tree, input: BehaviorDefinition) -> BehaviorIssue {
    use BehaviorIssue::*;
    use BehaviorNodeKind as B;
    if input.nodes.is_empty() {
        return Empty;
    }
    let mut names = HashSet::new();
    let mut parents = Vec::<usize>::new();
    let mut plan = Vec::<Node>::with_capacity(input.nodes.len());
    for (i, node) in input.nodes.iter().enumerate() {
        if (i == 0) != (node.depth == 0) {
            return InvalidRoot;
        }
        let Ok(depth) = usize::try_from(node.depth) else {
            return InvalidDepth;
        };
        if depth > parents.len() {
            return InvalidDepth;
        }
        if node.id.is_empty() || !names.insert(&node.id) {
            return DuplicateId;
        }
        let kind = match &node.kind {
            B::Selector => Kind::Selector,
            B::Sequence => Kind::Sequence,
            B::Inverter => Kind::Invert,
            _ => Kind::Leaf,
        };
        let children = input.nodes.get(i + 1).is_some_and(|n| n.depth > node.depth);
        if matches!(kind, Kind::Leaf) == children {
            return InvalidChildren;
        }
        if matches!(&node.kind,B::Condition(k)|B::Action(k) if k.is_empty()) {
            return MissingArgument;
        }
        parents.truncate(depth);
        if let Some(&parent) = parents.last() {
            plan[parent].children.push(i);
        }
        plan.push(Node {
            kind,
            children: vec![],
        });
        if children {
            parents.push(i);
        }
    }
    if plan
        .iter()
        .any(|node| matches!(node.kind, Kind::Invert) && node.children.len() != 1)
    {
        return InvalidChildren;
    }
    // Children follow their parent in source order. First compute each
    // subtree's entry leaf from the bottom up, then propagate exits down.
    let mut first = vec![0; plan.len()];
    for (i, node) in plan.iter().enumerate().rev() {
        first[i] = node.children.first().map_or(i, |&child| first[child]);
    }
    let mut jumps = vec![
        Exits {
            success: Step::Finish(Success),
            failure: Step::Finish(Failure)
        };
        plan.len()
    ];
    for (i, node) in plan.iter().enumerate() {
        let exits = jumps[i];
        let mut next = exits.follow(node.kind.initial());
        for &child in node.children.iter().rev() {
            let follow = |result| match node.kind.resolve(result) {
                Continue(()) => next,
                Break(value) => exits.follow(value),
            };
            jumps[child] = Exits {
                success: follow(Success),
                failure: follow(Failure),
            };
            next = Step::Leaf(first[child]);
        }
    }
    *tree = Tree {
        first: Some(first[0]),
        waiting: None,
        jumps,
    };
    Valid
}

pub fn visit(tree: &mut Tree, begin: bool, status: BehaviorStatus) -> BehaviorProbe {
    let next = if begin {
        tree.first.map(Step::Leaf)
    } else {
        tree.waiting.take().map(|i| tree.jumps[i].follow(status))
    };
    match next.unwrap_or(Step::Finish(Failure)) {
        Step::Finish(status) => BehaviorProbe {
            done: true,
            index: -1,
            status,
        },
        Step::Leaf(i) => {
            tree.waiting = Some(i);
            BehaviorProbe {
                done: false,
                index: i as i64,
                status: Failure,
            }
        }
    }
}
