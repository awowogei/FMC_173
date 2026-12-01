use std::{
    cell::Cell,
    ops::{Deref, DerefMut},
};

thread_local! {
    static TICK: Cell<u64> = const { Cell::new(1) };
}

pub fn advance_tick() {
    TICK.set(TICK.get() + 1);
}

#[derive(Default)]
pub struct Changed<T> {
    value: T,
    changed_tick: u64,
}

impl<T> Changed<T> {
    pub fn changed(&self) -> bool {
        self.changed_tick == TICK.get()
    }
}

impl<T> Deref for Changed<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.value
    }
}

impl<T> DerefMut for Changed<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.changed_tick = TICK.get();
        &mut self.value
    }
}
