mod aliases;
mod associated_types;
mod attributes;
mod cross_crate;
mod defaults;
mod evaluation;
mod for_entries;
mod fragments;
mod generics;
mod hygiene;
mod impl_blocks;
mod lints;
mod references;
mod shapes;
mod sources;
mod written_fields;

use std::cell::{Cell, RefCell};
use std::ops::Deref;
use std::rc::Rc;

use refield::{Refield, refield, refieldable};
use refield_test_models as models;

#[derive(Debug, PartialEq, Eq)]
struct NonClone(String);

#[derive(Debug, PartialEq, Eq)]
struct DerefRaw {
    a: i32,
    b: i32,
    unused: String,
}

trait ServiceTrait {
    type Config;
    fn build(raw: ServiceRaw) -> Self::Config;
}

#[derive(Refield, Debug, PartialEq, Eq)]
struct ServiceConfig {
    port: u16,
    host: String,
}

#[derive(Clone)]
#[allow(dead_code)]
struct ServiceRaw {
    port: u16,
    host: String,
}

/// A list of events for each thread, so that tests that run at the same time do not mix their
/// events.
type EventLog = std::thread::LocalKey<Events>;
type Events = std::cell::RefCell<Vec<&'static str>>;

fn record(log: &'static EventLog, event: &'static str) {
    log.with_borrow_mut(|log| log.push(event));
}

struct DropLogger {
    label: &'static str,
    log: &'static EventLog,
}

impl Drop for DropLogger {
    fn drop(&mut self) {
        record(self.log, self.label);
    }
}

fn recorded_events(log: &'static EventLog) -> Vec<&'static str> {
    log.with_borrow(Vec::clone)
}

fn block_on<F: core::future::Future>(future: F) -> F::Output {
    use core::task::{Context, Poll, Waker};

    let waker = Waker::noop();
    let mut context = Context::from_waker(waker);
    let mut future = core::pin::pin!(future);
    match future.as_mut().poll(&mut context) {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("the test future is always ready"),
    }
}
