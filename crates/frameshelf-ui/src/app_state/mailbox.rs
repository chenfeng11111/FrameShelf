use std::sync::mpsc::{SendError, Sender};
use std::sync::{Arc, Mutex};

use super::AppState;

/// A closure applied on the UI thread after background work completes.
pub type UiAction = Box<dyn FnOnce(&mut AppState) + Send>;

pub enum UiMessage {
    Apply(UiAction),
}

/// Producer half of the UI mailbox. Sending a message also wakes the Rune
/// event loop, so background progress updates are applied and repainted right
/// away instead of waiting for the next input event or timer.
#[derive(Clone)]
pub struct UiPoster {
    pub(super) tx: Sender<UiMessage>,
    pub(super) wake: Arc<Mutex<Option<rune::Waker>>>,
}

impl UiPoster {
    pub fn send(&self, message: UiMessage) -> Result<(), SendError<UiMessage>> {
        let result = self.tx.send(message);
        if result.is_ok() {
            let wake = self.wake.lock().ok().and_then(|guard| guard.clone());
            if let Some(wake) = wake {
                wake();
            }
        }
        result
    }
}
