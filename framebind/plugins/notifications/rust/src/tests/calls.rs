//! The four questions of the crate, and whose the calls and callbacks are.

use std::cell::RefCell;
use std::fmt::Debug;
use std::rc::Rc;

use framebind_core::plugin::{CallHandle, Outgoing, PermissionState, PluginError};
use framebind_core::{Scope, on_cleanup};

use crate::{
    Abilities, Notification, NotificationError, abilities, access, clear, open_settings,
    request_access, show, wire,
};

use super::{Heard, Phone, id, screen};

type Reply<T> = Result<T, NotificationError>;

/// Makes a call that `half` answers with `reply`, and checks its method and what the app gets.
#[track_caller]
fn assert_asks<T: Clone + Debug + PartialEq + 'static>(
    ask: impl FnOnce(Box<dyn FnOnce(Reply<T>)>) -> CallHandle,
    method: u32,
    reply: Vec<u8>,
    expected: Reply<T>,
) {
    let mut phone = Phone::answering(move |_| Ok(reply.clone()));
    let heard = Rc::new(RefCell::new(Vec::new()));
    let keep = Rc::clone(&heard);
    phone.update(|| ask(Box::new(move |reply| keep.borrow_mut().push(reply))));
    assert!(heard.borrow().is_empty(), "never from inside the call");
    phone.deliver();
    assert_eq!(*heard.borrow(), [expected]);
    let calls = phone.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!((calls[0].method, &calls[0].payload[..]), (method, &[][..]));
}

#[test]
fn each_question_gets_its_answer() {
    fn bad<T>() -> Reply<T> {
        Err(NotificationError::Plugin(PluginError::BadMessage))
    }
    let granted = Ok(PermissionState::Granted);
    assert_asks(access, wire::ACCESS, vec![1], granted);
    assert_asks(access, wire::ACCESS, vec![0], bad());
    let blocked = Ok(PermissionState::Blocked);
    assert_asks(request_access, wire::REQUEST_ACCESS, vec![3], blocked);
    assert_asks(open_settings, wire::OPEN_SETTINGS, vec![0], Ok(false));
    assert_asks(open_settings, wire::OPEN_SETTINGS, vec![2], bad());
    let mut android = Abilities::none();
    android.hides_on_lock_screen = true;
    android.tells_place_of_tap = true;
    let reply = vec![1, 1, 0, 1, 0, 0];
    assert_asks(abilities, wire::ABILITIES, reply, Ok(android));
    assert_asks(abilities, wire::ABILITIES, vec![1; 4], bad());
}

#[test]
fn a_clear_outlives_the_screen_that_made_it() {
    let mut phone = Phone::new();
    let screen = screen(&mut phone);
    let heard = Heard::default();
    let on_result = heard.listener();
    phone.update(|| screen.run(|| clear(on_result)));
    phone.update(|| screen.dispose());
    phone.deliver();
    let sent = phone.received();
    assert!(
        !sent.iter().any(|m| matches!(m, Outgoing::Cancel { .. })),
        "nothing is cancelled: {sent:?}"
    );
    let [Outgoing::Call { id, method, .. }] = &sent[..] else {
        panic!("one call: {sent:?}");
    };
    assert_eq!(*method, wire::CLEAR);
    phone.reply(*id, Ok(vec![]));
    assert_eq!(heard.take(), [], "nobody is left to tell");
}

#[test]
fn no_callback_runs_once_its_screen_is_gone() {
    let mut phone = Phone::new();
    let screen = screen(&mut phone);
    let heard = Heard::default();
    let on_result = heard.listener();
    phone.update(|| screen.run(|| show(id(0), Notification::fixed("Done"), on_result)));
    phone.deliver();
    let call = phone.calls()[0].id;
    phone.update(|| screen.dispose());
    phone.reply(call, Ok(vec![0]));
    assert_eq!(heard.take(), []);
}

#[test]
fn a_callback_runs_in_its_screens_scope() {
    let mut phone = Phone::new();
    let screen = screen(&mut phone);
    let seen: Rc<RefCell<Vec<Option<Scope>>>> = Rc::default();
    let cleaned: Rc<RefCell<u32>> = Rc::default();
    let (keep, count) = (Rc::clone(&seen), Rc::clone(&cleaned));
    phone.update(|| {
        screen.run(|| {
            show(id(0), Notification::fixed("Done"), move |_| {
                keep.borrow_mut().push(Scope::current());
                on_cleanup(move || *count.borrow_mut() += 1);
            });
        });
    });
    phone.deliver();
    let call = phone.calls()[0].id;
    phone.reply(call, Ok(vec![0]));
    assert_eq!(*seen.borrow(), [Some(screen)]);
    assert_eq!(*cleaned.borrow(), 0);
    phone.update(|| screen.dispose());
    assert_eq!(
        *cleaned.borrow(),
        1,
        "what it made lives as long as the screen"
    );
}

#[test]
fn a_refusal_never_runs_inside_the_call() {
    let mut phone = Phone::new();
    let heard = phone.show(0, Notification::fixed(""));
    assert_eq!(heard.take(), []);
    phone.deliver();
    assert_eq!(heard.take().len(), 1);
}
