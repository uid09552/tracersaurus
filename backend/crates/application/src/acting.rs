//! Who the running request acts for, so that storage can record it with every
//! change (ADR 0023). The value is set only while the wrapped future is polled.

use std::{
    cell::RefCell,
    future::Future,
    pin::Pin,
    task::{Context, Poll},
};

use crate::projects::Actor;

thread_local! {
    static CURRENT: RefCell<Option<Actor>> = const { RefCell::new(None) };
}

/// The actor of the future being polled, if there is one.
pub fn current() -> Option<Actor> {
    CURRENT.with(|c| c.borrow().clone())
}

/// A future that runs as `actor`.
pub struct Acting<F> {
    actor: Actor,
    inner: Pin<Box<F>>,
}

pub fn acting<F: Future>(actor: Actor, inner: F) -> Acting<F> {
    Acting {
        actor,
        inner: Box::pin(inner),
    }
}

/// Puts the previous actor back, also if the future panics.
struct Restore(Option<Actor>);

impl Drop for Restore {
    fn drop(&mut self) {
        let previous = self.0.take();
        CURRENT.with(|c| *c.borrow_mut() = previous);
    }
}

impl<F: Future> Future for Acting<F> {
    type Output = F::Output;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<F::Output> {
        let actor = self.actor.clone();
        let _restore = Restore(CURRENT.with(|c| c.borrow_mut().replace(actor)));
        self.inner.as_mut().poll(cx)
    }
}
