use crate::{SpeechOptions, SpeechOutcome};
use objc2::{
    ClassType, DeclaredClass, ProtocolType, class, declare_class, extern_protocol, msg_send,
    msg_send_id,
    mutability::Immutable,
    rc::Retained,
    runtime::{AnyObject, Bool, NSObject, NSObjectProtocol, ProtocolObject},
};
use objc2_foundation::{MainThreadMarker, NSString};
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
    sync::Mutex,
};
use tokio::sync::oneshot;

#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {
    static AVSpeechUtteranceDefaultSpeechRate: f32;
    static AVSpeechUtteranceMaximumSpeechRate: f32;
}

extern_protocol!(
    unsafe trait AVSpeechSynthesizerDelegate: NSObjectProtocol {
        #[method(speechSynthesizer:didFinishSpeechUtterance:)]
        unsafe fn did_finish(&self, synthesizer: &AnyObject, utterance: &AnyObject);

        #[method(speechSynthesizer:didCancelSpeechUtterance:)]
        unsafe fn did_cancel(&self, synthesizer: &AnyObject, utterance: &AnyObject);
    }

    unsafe impl ProtocolType for dyn AVSpeechSynthesizerDelegate {}
);

declare_class!(
    struct SpeechDelegate;

    unsafe impl ClassType for SpeechDelegate {
        type Super = NSObject;
        type Mutability = Immutable;
        const NAME: &'static str = "XRackSpeechDelegate";
    }

    impl DeclaredClass for SpeechDelegate {
        type Ivars = Mutex<Option<oneshot::Sender<SpeechOutcome>>>;
    }

    unsafe impl NSObjectProtocol for SpeechDelegate {}

    unsafe impl AVSpeechSynthesizerDelegate for SpeechDelegate {
        #[method(speechSynthesizer:didFinishSpeechUtterance:)]
        fn did_finish(&self, _: &AnyObject, _: &AnyObject) {
            self.complete(SpeechOutcome::Completed);
        }

        #[method(speechSynthesizer:didCancelSpeechUtterance:)]
        fn did_cancel(&self, _: &AnyObject, _: &AnyObject) {
            self.complete(SpeechOutcome::Stopped);
        }
    }
);

impl SpeechDelegate {
    fn complete(&self, outcome: SpeechOutcome) {
        let reply = self.ivars().lock().ok().and_then(|mut reply| reply.take());
        if let Some(reply) = reply {
            let _ = reply.send(outcome);
        }
    }
}

struct Playback {
    synthesizer: Retained<AnyObject>,
    delegate: Retained<SpeechDelegate>,
}

impl Playback {
    fn stop(&self) {
        self.delegate.complete(SpeechOutcome::Stopped);
        // SAFETY: The synthesizer is retained and only controlled from the UIKit thread.
        let _: Bool = unsafe { msg_send![&*self.synthesizer, stopSpeakingAtBoundary: 0isize] };
    }
}

thread_local! {
    static ACTIVE: RefCell<Weak<Playback>> = RefCell::default();
}

pub(crate) fn stop() {
    let active = ACTIVE.with(|active| active.take().upgrade());
    if let Some(active) = active {
        active.stop();
    }
}

struct Guard(Rc<Playback>);

impl Drop for Guard {
    fn drop(&mut self) {
        let stopped = ACTIVE.with(|active| {
            let current = active.borrow().as_ptr() == Rc::as_ptr(&self.0);
            if current {
                active.take();
            }
            current
        });
        if stopped {
            self.0.stop();
        }
    }
}

pub(crate) async fn speak(text: &str, options: &SpeechOptions) -> Result<SpeechOutcome, String> {
    let main = MainThreadMarker::new().ok_or("Speech must run on the iOS UI thread.")?;
    let (send, receive) = oneshot::channel();
    let allocated = main
        .alloc::<SpeechDelegate>()
        .set_ivars(Mutex::new(Some(send)));
    let text = NSString::from_str(text);
    // SAFETY: UIKit owns this thread. AVFoundation retains the utterance after enqueueing it.
    let (synthesizer, delegate, utterance) = unsafe {
        let delegate: Retained<SpeechDelegate> = msg_send_id![super(allocated), init];
        let synthesizer: Retained<AnyObject> = msg_send_id![class!(AVSpeechSynthesizer), new];
        let utterance: Retained<AnyObject> =
            msg_send_id![class!(AVSpeechUtterance), speechUtteranceWithString: &*text];
        if let Some(language) = &options.language {
            let tag = NSString::from_str(language.trim());
            let voice: Option<Retained<AnyObject>> =
                msg_send_id![class!(AVSpeechSynthesisVoice), voiceWithLanguage: &*tag];
            let voice =
                voice.ok_or_else(|| format!("No speech voice is available for {language}."))?;
            let _: () = msg_send![&*utterance, setVoice: &*voice];
        }
        let rate = (AVSpeechUtteranceDefaultSpeechRate * options.rate)
            .min(AVSpeechUtteranceMaximumSpeechRate);
        let _: () = msg_send![&*utterance, setRate: rate];
        let protocol: &ProtocolObject<dyn AVSpeechSynthesizerDelegate> =
            ProtocolObject::from_ref(&*delegate);
        let _: () = msg_send![&*synthesizer, setDelegate: protocol];
        (synthesizer, delegate, utterance)
    };
    stop();
    let playback = Rc::new(Playback {
        synthesizer,
        delegate,
    });
    ACTIVE.with(|active| active.replace(Rc::downgrade(&playback)));
    let guard = Guard(playback);
    // SAFETY: The synthesizer and delegate outlive this utterance.
    let _: () = unsafe { msg_send![&*guard.0.synthesizer, speakUtterance: &*utterance] };
    receive
        .await
        .map_err(|_| "The speech engine closed.".to_owned())
}
