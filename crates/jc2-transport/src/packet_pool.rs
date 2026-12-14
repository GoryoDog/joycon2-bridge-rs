//! A bounded pool per worker thread. ATT MTU 517 needs L2CAP packet MTU 521.

use std::cell::RefCell;
use std::marker::PhantomData;
use std::rc::Rc;

const MTU: usize = 521;
const CAPACITY: usize = 64;

#[derive(Default)]
struct LocalPool {
    used: usize,
    free: Vec<Box<[u8]>>,
}

thread_local! {
    static POOL: RefCell<LocalPool> = RefCell::default();
}

pub(crate) struct Packet521 {
    bytes: Option<Box<[u8]>>,
    // A packet must return to the same worker-thread pool.
    local: PhantomData<Rc<()>>,
}

impl AsRef<[u8]> for Packet521 {
    fn as_ref(&self) -> &[u8] {
        self.bytes.as_ref().expect("live packet").as_ref()
    }
}

impl AsMut<[u8]> for Packet521 {
    fn as_mut(&mut self) -> &mut [u8] {
        self.bytes.as_mut().expect("live packet").as_mut()
    }
}

impl trouble_host::Packet for Packet521 {}

impl Drop for Packet521 {
    fn drop(&mut self) {
        if let Some(bytes) = self.bytes.take() {
            let _ = POOL.try_with(|pool| {
                let mut pool = pool.borrow_mut();
                pool.used -= 1;
                pool.free.push(bytes);
            });
        }
    }
}

pub(crate) struct PacketPool521;

impl trouble_host::PacketPool for PacketPool521 {
    type Packet = Packet521;
    const MTU: usize = MTU;

    fn allocate() -> Option<Self::Packet> {
        POOL.with(|pool| {
            let mut pool = pool.borrow_mut();
            if pool.used == CAPACITY {
                return None;
            }
            pool.used += 1;
            Some(Packet521 {
                bytes: Some(
                    pool.free
                        .pop()
                        .unwrap_or_else(|| vec![0; MTU].into_boxed_slice()),
                ),
                local: PhantomData,
            })
        })
    }

    fn capacity() -> usize {
        CAPACITY
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use trouble_host::PacketPool;

    #[test]
    fn packet_budget_is_bounded_and_recovers_after_release() {
        let mut held: Vec<_> = (0..CAPACITY)
            .map(|_| PacketPool521::allocate().unwrap())
            .collect();
        assert!(PacketPool521::allocate().is_none());
        assert_eq!(held[0].as_ref().len() - 4, 517);
        held.pop();
        assert!(PacketPool521::allocate().is_some());
    }
}
