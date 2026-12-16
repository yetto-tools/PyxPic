//! Tiempo de simulación en picosegundos y una cola de eventos con orden estable.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

/// Picosegundos desde el inicio de la simulación. Un `u64` llega a ~213 días de tiempo simulado.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SimTime(pub u64);

impl SimTime {
    pub const ZERO: SimTime = SimTime(0);

    pub fn from_ns(ns: f64) -> SimTime {
        SimTime((ns * 1000.0).round() as u64)
    }

    pub fn ps(self) -> u64 {
        self.0
    }

    pub fn ns(self) -> f64 {
        self.0 as f64 / 1000.0
    }

    pub fn plus_ps(self, ps: u64) -> SimTime {
        SimTime(self.0 + ps)
    }
}

struct Entry<T> {
    at: SimTime,
    seq: u64,
    item: T,
}

impl<T> PartialEq for Entry<T> {
    fn eq(&self, o: &Self) -> bool {
        (self.at, self.seq) == (o.at, o.seq)
    }
}
impl<T> Eq for Entry<T> {}
impl<T> PartialOrd for Entry<T> {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl<T> Ord for Entry<T> {
    // BinaryHeap saca el mayor: se invierte para que salga el más temprano y, a igual hora, el que entró primero
    fn cmp(&self, o: &Self) -> Ordering {
        (o.at, o.seq).cmp(&(self.at, self.seq))
    }
}

/// Eventos futuros por hora. A igual hora salen en el orden en que se agendaron (así una corrida es reproducible).
pub struct EventQueue<T> {
    heap: BinaryHeap<Entry<T>>,
    seq: u64,
}

impl<T> Default for EventQueue<T> {
    fn default() -> Self {
        EventQueue { heap: BinaryHeap::new(), seq: 0 }
    }
}

impl<T> EventQueue<T> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn schedule(&mut self, at: SimTime, item: T) {
        self.seq += 1;
        self.heap.push(Entry { at, seq: self.seq, item });
    }

    pub fn next_time(&self) -> Option<SimTime> {
        self.heap.peek().map(|e| e.at)
    }

    /// El evento más temprano si su hora es `<= now`.
    pub fn pop_due(&mut self, now: SimTime) -> Option<(SimTime, T)> {
        if self.heap.peek().is_some_and(|e| e.at <= now) {
            self.heap.pop().map(|e| (e.at, e.item))
        } else {
            None
        }
    }

    pub fn len(&self) -> usize {
        self.heap.len()
    }

    pub fn is_empty(&self) -> bool {
        self.heap.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_come_out_by_time_then_by_arrival() {
        let mut q = EventQueue::new();
        q.schedule(SimTime(30), "c");
        q.schedule(SimTime(10), "a1");
        q.schedule(SimTime(10), "a2");
        q.schedule(SimTime(20), "b");
        assert_eq!(q.next_time(), Some(SimTime(10)));
        assert!(q.pop_due(SimTime(5)).is_none());
        let mut out = Vec::new();
        while let Some((_, e)) = q.pop_due(SimTime(100)) {
            out.push(e);
        }
        assert_eq!(out, ["a1", "a2", "b", "c"]);
        assert!(q.is_empty());
    }

    #[test]
    fn picoseconds_round_trip() {
        assert_eq!(SimTime::from_ns(250.0), SimTime(250_000));
        assert_eq!(SimTime(250_000).ns(), 250.0);
    }
}
