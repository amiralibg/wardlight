//! No browsers here yet (Windows): the same names, and nobody ever joins.

use crate::setup::Browser;
use crate::wire::{Said, Tell};

pub enum Event {
    Joined(Link),
    Said(u64, Said),
    Left(u64),
}

#[derive(Clone)]
pub struct Link {
    pub id: u64,
    pub browser: Browser,
    pub pid: i32,
}

impl Link {
    pub fn tell(&self, _: &Tell) {}
}

pub struct Server(());
