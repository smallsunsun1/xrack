//! One-shot text diagnostics. Only the UI thread can resolve the prepared
//! scene. Replies contain geometry and offsets, never content or destinations.
use super::inspection::WindowInspector;
use crate::Node;
use std::{
    collections::VecDeque,
    rc::{Rc, Weak},
    sync::mpsc::Sender,
};
use web_time::Instant;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct InspectedText {
    pub snapshot: u64,
    pub kind: &'static str,
    pub revision: i64,
    pub focused: bool,
    pub read_only: bool,
    pub placeholder: bool,
    pub composing: bool,
    pub committed: [usize; 2],
    pub displayed: [usize; 2],
    pub selection: Option<[usize; 2]>,
    pub selection_utf16: Option<[usize; 2]>,
    pub preedit: Option<[usize; 2]>,
    pub caret: Option<[f32; 4]>,
    pub viewport: [f32; 4],
    pub scroll: [f32; 2],
    pub max_scroll: [f32; 2],
    pub handles: Vec<[f32; 3]>,
    pub magnifier: Option<[f32; 4]>,
    pub runs: usize,
    pub links: usize,
    pub anchors: usize,
    pub images: usize,
    pub tables: usize,
    pub paragraphs: usize,
    pub unit: &'static str,
    pub line_count: usize,
    pub count: usize,
    pub offset: usize,
    pub items: Vec<InspectedTextLine>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct InspectedTextLine {
    pub range: Option<[usize; 2]>,
    pub rect: [f32; 4],
    pub visible: bool,
    pub rtl: Option<bool>,
    pub cell: Option<[u16; 5]>,
    pub marks: Vec<&'static str>,
}

pub struct TextInspectionRequest {
    pub path: Vec<usize>,
    pub generation: u64,
    pub deadline: Instant,
    pub offset: usize,
    pub limit: usize,
    pub reply: Sender<Result<InspectedText, &'static str>>,
}

struct Stamp {
    scene: Weak<Node>,
    path: Vec<usize>,
    fingerprint: u64,
    sequence: u64,
}

#[derive(Default)]
pub(super) struct TextInspections {
    pending: Option<(Weak<Node>, TextInspectionRequest)>,
    sequence: u64,
    recent: VecDeque<Stamp>,
}

impl TextInspections {
    pub(super) fn pending(&self) -> bool {
        self.pending.is_some()
    }

    fn stamp(&mut self, scene: &Rc<Node>, path: Vec<usize>, fingerprint: u64) -> u64 {
        // A token is an opaque counter. The local fingerprint is never
        // serialized. Paging does not retain a scene, editor or password.
        let scene = Rc::downgrade(scene);
        if let Some(at) = self.recent.iter().position(|s| s.path == path)
            && let Some(last) = self.recent.remove(at)
            && last.scene.ptr_eq(&scene)
            && last.fingerprint == fingerprint
        {
            let id = last.sequence;
            self.recent.push_back(last);
            return id;
        }
        if self.recent.len() >= 16 {
            self.recent.pop_front();
        }
        self.sequence = self.sequence.wrapping_add(1);
        self.recent.push_back(Stamp {
            scene,
            path,
            fingerprint,
            sequence: self.sequence,
        });
        self.sequence
    }
}

impl WindowInspector {
    pub fn request_text(&self, scene: &Rc<Node>, request: TextInspectionRequest) {
        let mut state = self.0.borrow_mut();
        let reason = if request.generation != state.generation {
            "REVISION_CONFLICT"
        } else if !(1..=48).contains(&request.limit) {
            "INVALID_ARGUMENT"
        } else if request.deadline <= Instant::now() {
            "DEADLINE_EXCEEDED"
        } else if state
            .text_reads
            .pending
            .as_ref()
            .is_some_and(|(_, q)| q.deadline > Instant::now())
        {
            "BUSY"
        } else {
            state.text_reads.pending = Some((Rc::downgrade(scene), request));
            return;
        };
        let _ = request.reply.send(Err(reason));
    }

    pub fn answer_text(
        &self,
        scene: &Rc<Node>,
        read: impl FnOnce(&TextInspectionRequest) -> Result<(InspectedText, u64), &'static str>,
    ) {
        let Some((expected, request)) = self.0.borrow_mut().text_reads.pending.take() else {
            return;
        };
        let reply = if request.deadline <= Instant::now() {
            Err("DEADLINE_EXCEEDED")
        } else if self.0.borrow().generation != request.generation
            || !Weak::ptr_eq(&expected, &Rc::downgrade(scene))
        {
            Err("REVISION_CONFLICT")
        } else if scene
            .at_path(&request.path)
            .is_some_and(Node::has_sensitive_input)
        {
            Err("DENIED")
        } else {
            read(&request).map(|(mut info, fingerprint)| {
                info.snapshot =
                    self.0
                        .borrow_mut()
                        .text_reads
                        .stamp(scene, request.path, fingerprint);
                info
            })
        };
        let _ = request.reply.send(reply);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc, time::Duration};

    fn query() -> (
        TextInspectionRequest,
        mpsc::Receiver<Result<InspectedText, &'static str>>,
    ) {
        let (reply, rx) = mpsc::channel();
        (
            TextInspectionRequest {
                path: Vec::new(),
                generation: 0,
                deadline: Instant::now() + Duration::from_secs(1),
                offset: 0,
                limit: 2,
                reply,
            },
            rx,
        )
    }
    #[test]
    fn editor_reads_are_one_shot_and_never_enable_recording_or_control() {
        let inspector = WindowInspector::default();
        let scene = Rc::new(Node::new("TextArea", None));
        let read = |fingerprint| {
            let (q, rx) = query();
            inspector.request_text(&scene, q);
            assert!(inspector.observing() && !inspector.attached());
            assert!(inspector.recording().is_none());
            let (other, failed) = query();
            inspector.request_text(&scene, other);
            assert_eq!(failed.try_recv().unwrap().unwrap_err(), "BUSY");
            inspector.answer_text(&scene, |_| Ok((InspectedText::default(), fingerprint)));
            assert!(!inspector.observing());
            rx.try_recv().unwrap().unwrap().snapshot
        };
        let a = read(14);
        assert_eq!(a, read(14));
        assert_ne!(a, read(15));
        assert_ne!(a, read(14));
        let (q, rx) = query();
        inspector.request_text(&scene, q);
        inspector.answer_text(&Rc::new((*scene).clone()), |_| panic!("stale scene"));
        assert_eq!(rx.try_recv().unwrap(), Err("REVISION_CONFLICT"));
        let (q, rx) = query();
        inspector.request_text(&scene, q);
        inspector.advance_generation();
        inspector.answer_text(&scene, |_| panic!("stale generation"));
        assert_eq!(rx.try_recv().unwrap(), Err("REVISION_CONFLICT"));
    }

    #[test]
    fn invalid_text_reads_fail_before_building_a_page() {
        let inspector = WindowInspector::default();
        for purpose in [
            crate::InputPurpose::CurrentPassword,
            crate::InputPurpose::NewPassword,
            crate::InputPurpose::OneTimeCode,
        ] {
            let mut editor = Node::new("LineEdit", None);
            editor.set_property("input-purpose", purpose.into());
            let editor = Rc::new(editor);
            let (q, rx) = query();
            inspector.request_text(&editor, q);
            inspector.answer_text(&editor, |_| panic!("sensitive input inspected"));
            assert_eq!(rx.try_recv().unwrap(), Err("DENIED"));
        }
        let mut secret = Node::new("LineEdit", None);
        secret.set_property("input-type", crate::InputType::Password.into());
        let secret = Rc::new(secret);
        let (q, rx) = query();
        inspector.request_text(&secret, q);
        inspector.answer_text(&secret, |_| panic!("secret inspected"));
        assert_eq!(rx.try_recv().unwrap(), Err("DENIED"));
        let (mut q, rx) = query();
        q.limit = 49;
        inspector.request_text(&secret, q);
        assert_eq!(rx.try_recv().unwrap(), Err("INVALID_ARGUMENT"));
        let (mut q, rx) = query();
        q.deadline = Instant::now();
        inspector.request_text(&secret, q);
        assert_eq!(rx.try_recv().unwrap(), Err("DEADLINE_EXCEEDED"));
    }
}
