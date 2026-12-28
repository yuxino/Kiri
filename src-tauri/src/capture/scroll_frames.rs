//! Raw scrolling frames have their own byte-bounded queue. Encoder queues drop
//! the newest frame; stitching needs both chronological bridges and the latest
//! view, so overload instead thins the closest interior sample.
use std::collections::VecDeque;
use std::sync::mpsc::{RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

pub const MAX_QUEUE_BYTES: usize = 96 * 1024 * 1024;
const MAX_QUEUE_FRAMES: usize = 8;

pub struct ScrollFrame {
    /// Tightly packed, top-left-origin BGRA pixels at native resolution.
    pub pixels: Arc<Vec<u8>>,
    /// An optional intermediate sample, never part of the thinning order.
    pub(crate) bridge: Option<Box<ScrollFrame>>,
    pub width: u32,
    pub height: u32,
    pub stride: usize,
    pub sequence: u64,
    pub captured_at: Instant,
    /// Cumulative omitted frames when this frame leaves the queue.
    pub dropped_frames: u64,
}

struct State {
    frames: VecDeque<ScrollFrame>,
    // Count the canonical queue at full size even if two frames share pixels.
    // A single provisional bridge fits in the buffer saved by that sharing.
    pending: Option<Box<ScrollFrame>>,
    bytes: usize,
    sequence: u64,
    dropped: u64,
    senders: usize,
    receiver_alive: bool,
}

struct Shared {
    state: Mutex<State>,
    ready: Condvar,
    max_bytes: usize,
    max_frames: usize,
}

pub(crate) struct ScrollFrameSender(Arc<Shared>);
pub struct ScrollFrameReceiver(Arc<Shared>);

pub(crate) fn channel() -> (ScrollFrameSender, ScrollFrameReceiver) {
    bounded_channel(MAX_QUEUE_BYTES, MAX_QUEUE_FRAMES)
}

fn bounded_channel(
    max_bytes: usize,
    max_frames: usize,
) -> (ScrollFrameSender, ScrollFrameReceiver) {
    let shared = Arc::new(Shared {
        state: Mutex::new(State {
            frames: VecDeque::new(),
            pending: None,
            bytes: 0,
            sequence: 0,
            dropped: 0,
            senders: 1,
            receiver_alive: true,
        }),
        ready: Condvar::new(),
        max_bytes,
        max_frames,
    });
    (
        ScrollFrameSender(Arc::clone(&shared)),
        ScrollFrameReceiver(shared),
    )
}

impl ScrollFrameSender {
    /// Native callbacks never wait for consumer progress. Dimensions and buffer
    /// length must agree; invalid frames never become padded/corrupted evidence.
    pub(crate) fn send(
        &self,
        pixels: Vec<u8>,
        width: u32,
        height: u32,
        captured_at: Instant,
    ) -> bool {
        let Some(stride) = (width as usize).checked_mul(4) else {
            return false;
        };
        let Some(expected) = stride.checked_mul(height as usize) else {
            return false;
        };
        if width == 0 || height == 0 || pixels.len() != expected || expected > self.0.max_bytes {
            return false;
        }
        let mut state = self.0.state.lock().unwrap_or_else(|p| p.into_inner());
        if !state.receiver_alive {
            return false;
        }
        state.sequence += 1;
        let sequence = state.sequence;
        state.bytes += pixels.len();
        state.frames.push_back(ScrollFrame {
            pixels: Arc::new(pixels),
            bridge: None,
            width,
            height,
            stride,
            sequence,
            captured_at,
            dropped_frames: 0,
        });
        while state.frames.len() > self.0.max_frames || state.bytes > self.0.max_bytes {
            // Preserve oldest unread view and newest view whenever the budget
            // can hold both. Remove the most redundant temporal interior point.
            let index = if state.frames.len() > 2 {
                (1..state.frames.len() - 1)
                    .min_by_key(|&i| state.frames[i + 1].sequence - state.frames[i - 1].sequence)
                    .unwrap_or(1)
            } else {
                0
            };
            if let Some(removed) = state.frames.remove(index) {
                state.bytes -= removed.pixels.len();
                // A pause may end on this very send. Check the newest pair
                // and its immediate predecessor, never scan the pixel queue.
                if state.bytes <= self.0.max_bytes
                    && state.frames.len() <= self.0.max_frames
                    && index > 0
                    && share_pause(&mut state.frames, &removed)
                    && state.frames[index - 1].pixels != removed.pixels
                    // Only a replacement risks displacing an earlier bridge.
                    // The retained successor already covers an identical view.
                    && (state.pending.is_none()
                        || !same_view(&removed, &state.frames[index]))
                {
                    // Prefer the most recent non-redundant bridge. The main
                    // thinning order and all capture times remain unchanged.
                    if state.pending.replace(Box::new(removed)).is_some() {
                        state.dropped += 1;
                    }
                } else {
                    state.dropped += 1;
                }
            }
        }
        // Recheck the loan after every send, including refills after a pop.
        // The donor may itself have been evicted, or left with the consumer.
        if let Some(bridge) = &state.pending {
            let fits = state.frames.len() < self.0.max_frames
                && bridge.pixels.capacity() <= self.0.max_bytes - state.bytes;
            let still_shared = fits
                || state
                    .frames
                    .iter()
                    .zip(state.frames.iter().skip(1))
                    .any(|(a, b)| {
                        Arc::ptr_eq(&a.pixels, &b.pixels)
                            && bridge.pixels.len() <= b.pixels.len()
                            && bridge.pixels.capacity() <= b.pixels.capacity()
                    });
            if !still_shared {
                state.pending = None;
                state.dropped += 1;
            }
        }
        self.0.ready.notify_one();
        true
    }
}

fn same_view(a: &ScrollFrame, b: &ScrollFrame) -> bool {
    a.width == b.width
        && a.height == b.height
        && (Arc::ptr_eq(&a.pixels, &b.pixels) || a.pixels == b.pixels)
}

fn share_pause(frames: &mut VecDeque<ScrollFrame>, removed: &ScrollFrame) -> bool {
    for i in (1..frames.len()).rev().take(2) {
        let prev = &frames[i - 1];
        let next = &frames[i];
        if prev.pixels.capacity() == next.pixels.capacity()
            && removed.pixels.len() <= next.pixels.len()
            && removed.pixels.capacity() <= next.pixels.capacity()
            && same_view(prev, next)
        {
            frames[i].pixels = Arc::clone(&prev.pixels);
            return true;
        }
    }
    false
}

impl Clone for ScrollFrameSender {
    fn clone(&self) -> Self {
        self.0
            .state
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .senders += 1;
        Self(Arc::clone(&self.0))
    }
}

impl Drop for ScrollFrameSender {
    fn drop(&mut self) {
        self.0
            .state
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .senders -= 1;
        self.0.ready.notify_all();
    }
}

fn pop(state: &mut State) -> Option<ScrollFrame> {
    let mut frame = state.frames.pop_front()?;
    state.bytes -= frame.pixels.len();
    if state
        .pending
        .as_ref()
        .is_some_and(|f| f.sequence < frame.sequence)
    {
        frame.bridge = state.pending.take();
        if let Some(bridge) = &mut frame.bridge {
            bridge.dropped_frames = state.dropped;
        }
    }
    frame.dropped_frames = state.dropped;
    Some(frame)
}

impl ScrollFrameReceiver {
    pub fn try_recv(&self) -> Result<ScrollFrame, TryRecvError> {
        let mut state = self.0.state.lock().unwrap_or_else(|p| p.into_inner());
        pop(&mut state).ok_or(if state.senders == 0 {
            TryRecvError::Disconnected
        } else {
            TryRecvError::Empty
        })
    }

    pub fn recv_timeout(&self, timeout: Duration) -> Result<ScrollFrame, RecvTimeoutError> {
        let state = self.0.state.lock().unwrap_or_else(|p| p.into_inner());
        let (mut state, _) = self
            .0
            .ready
            .wait_timeout_while(state, timeout, |state| {
                state.frames.is_empty() && state.senders > 0
            })
            .unwrap_or_else(|p| p.into_inner());
        pop(&mut state).ok_or(if state.senders == 0 {
            RecvTimeoutError::Disconnected
        } else {
            RecvTimeoutError::Timeout
        })
    }
}

impl Drop for ScrollFrameReceiver {
    fn drop(&mut self) {
        let mut state = self.0.state.lock().unwrap_or_else(|p| p.into_inner());
        state.receiver_alive = false;
        state.frames.clear();
        state.pending = None;
        state.bytes = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resumed_motion_retains_the_only_bridge_in_either_direction() {
        for (offsets, wanted) in [
            (&[0, 900, 1800, 1800, 1950][..], 900),
            (&[0, 900, 1800, 1800, 1800, 1950][..], 900),
            (&[0, 900, 1800, 1800, 1800, 1950, 1950][..], 900),
            (&[0, 75, 150, 150, 150, 1050, 1950][..], 1050),
        ] {
            for reverse in [false, true] {
                let (tx, rx) = bounded_channel(16, 8);
                let position = |y: u32| if reverse { 1950 - y } else { y };
                for &y in offsets {
                    assert!(tx.send(position(y).to_le_bytes().to_vec(), 1, 1, Instant::now()));
                }
                let mut delivered = Vec::new();
                while let Ok(frame) = rx.try_recv() {
                    if let Some(bridge) = frame.bridge {
                        delivered.push(bridge.sequence);
                        assert_eq!(bridge.pixels.as_slice(), position(wanted).to_le_bytes());
                    }
                    delivered.push(frame.sequence);
                }
                assert!(delivered.windows(2).all(|pair| pair[0] < pair[1]));
                assert_eq!(delivered.len(), 5);
                assert!(delivered.contains(&(offsets.len() as u64)));
            }
        }
    }

    #[test]
    fn a_one_byte_change_is_not_a_repeated_successor() {
        let (tx, _rx) = bounded_channel(16, 8);
        for last in [0, 1, 2, 2, 2, 3, 4] {
            assert!(tx.send(vec![0, 0, 0, last], 1, 1, Instant::now()));
        }
        let s = tx.0.state.lock().unwrap();
        let bridge = s.pending.as_ref().unwrap();
        assert_eq!(bridge.sequence, 6);
        assert_eq!(bridge.pixels[3], 3);
        assert_eq!(s.frames.back().unwrap().pixels[3], 4);
    }

    #[test]
    fn refill_uses_free_space_then_releases_the_bridge_when_the_loan_expires() {
        let (tx, rx) = bounded_channel(16, 8);
        for value in [1, 2, 3, 3, 3, 4, 5] {
            assert!(tx.send(vec![value; 4], 1, 1, Instant::now()));
        }
        for seq in [1, 3] {
            assert_eq!(rx.try_recv().unwrap().sequence, seq);
        }
        for value in [6, 7] {
            assert!(tx.send(vec![value; 4], 1, 1, Instant::now()));
            let s = tx.0.state.lock().unwrap();
            assert_eq!(
                s.pending.as_ref().map(|b| b.sequence),
                (value == 6).then_some(6)
            );
            assert_eq!(
                s.bytes + s.pending.as_ref().map_or(0, |b| b.pixels.len()),
                16
            );
        }
        for seq in [5, 7, 8, 9] {
            let frame = rx.try_recv().unwrap();
            assert_eq!(frame.sequence, seq);
            assert!(frame.bridge.is_none());
            assert_eq!(frame.dropped_frames, 3);
        }
    }

    #[test]
    fn identical_tail_lends_one_buffer_without_changing_delivery_slots() {
        for (bytes, frames) in [(64, 4), (32, 8)] {
            let (tx, rx) = bounded_channel(bytes, frames);
            for value in [1, 2, 3, 4, 4] {
                assert!(tx.send(vec![value; 8], 2, 1, Instant::now()));
            }
            {
                let s = tx.0.state.lock().unwrap();
                assert_eq!((s.bytes, s.frames.len()), (32, 4));
                assert!(Arc::ptr_eq(&s.frames[2].pixels, &s.frames[3].pixels));
                assert_eq!(s.pending.as_ref().unwrap().sequence, 2);
            }
            let mut delivered = Vec::new();
            for seq in [1, 3, 4, 5] {
                let frame = rx.try_recv().unwrap();
                assert_eq!(frame.sequence, seq);
                assert_eq!(frame.dropped_frames, 0);
                if let Some(bridge) = frame.bridge {
                    delivered.push((bridge.sequence, bridge.pixels[0]));
                }
                delivered.push((seq, frame.pixels[0]));
            }
            assert_eq!(delivered, [(1, 1), (2, 2), (3, 3), (4, 4), (5, 4)]);
        }
    }

    #[test]
    fn motion_after_a_duplicate_keeps_the_canonical_bridge() {
        let (tx, rx) = bounded_channel(16, 8);
        for y in [0u32, 75, 900, 1800, 1875, 1875, 1950] {
            assert!(tx.send(y.to_le_bytes().to_vec(), 1, 1, Instant::now()));
        }
        for (seq, y) in [(1, 0u32), (3, 900), (5, 1875), (7, 1950)] {
            let frame = rx.try_recv().unwrap();
            assert_eq!(frame.sequence, seq);
            assert_eq!(frame.pixels.as_slice(), y.to_le_bytes());
            assert_eq!(frame.dropped_frames, 3);
            assert!(frame.bridge.is_none());
        }
    }

    #[test]
    fn sharing_requires_identical_pixels_and_geometry() {
        for (w, h, last) in [(2, 1, 5), (1, 2, 4)] {
            let (tx, rx) = bounded_channel(32, 8);
            for value in 1..=4 {
                assert!(tx.send(vec![value; 8], 2, 1, Instant::now()));
            }
            let mut tail = vec![4; 8];
            tail[7] = last;
            assert!(tx.send(tail, w, h, Instant::now()));
            for seq in [1, 3, 4, 5] {
                let frame = rx.try_recv().unwrap();
                assert_eq!(frame.sequence, seq);
                assert!(frame.bridge.is_none());
            }
        }
    }

    #[test]
    fn overload_retains_ordered_bridge_frames_and_latest_without_exceeding_budget() {
        let (tx, rx) = bounded_channel(5 * 12, 5);
        for _ in 0..40 {
            assert!(tx.send(vec![0; 12], 3, 1, Instant::now()));
        }
        let mut sequences = Vec::new();
        while let Ok(frame) = rx.try_recv() {
            assert_eq!(frame.dropped_frames, 35);
            sequences.push(frame.sequence);
        }
        assert_eq!(sequences.len(), 5);
        assert_eq!(sequences[0], 1);
        assert_eq!(sequences[4], 40);
        assert!(sequences.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(
            sequences[1] > 2,
            "retain temporal bridges, not only oldest adjacent frames"
        );
    }

    #[test]
    fn byte_budget_applies_independently_of_frame_limit() {
        let (tx, rx) = bounded_channel(24, 8);
        for _ in 0..10 {
            assert!(tx.send(vec![0; 12], 3, 1, Instant::now()));
        }
        assert_eq!(rx.try_recv().unwrap().sequence, 1);
        assert_eq!(rx.try_recv().unwrap().sequence, 10);
        assert!(matches!(rx.try_recv(), Err(TryRecvError::Empty)));
    }

    #[test]
    fn odd_dimensions_are_preserved_and_invalid_frames_are_rejected() {
        let (tx, rx) = bounded_channel(100, 8);
        assert!(!tx.send(vec![0; 35], 3, 3, Instant::now()));
        assert!(!tx.send(vec![0; 104], 26, 1, Instant::now()));
        assert!(tx.send(vec![7; 36], 3, 3, Instant::now()));
        let frame = rx.try_recv().unwrap();
        assert_eq!((frame.width, frame.height, frame.stride), (3, 3, 12));
        assert_eq!(*frame.pixels, vec![7; 36]);
    }

    #[test]
    fn shutdown_drains_frames_and_disconnects_after_last_sender() {
        let (tx, rx) = bounded_channel(100, 8);
        let cloned = tx.clone();
        tx.send(vec![0; 4], 1, 1, Instant::now());
        drop(tx);
        assert!(rx.try_recv().is_ok());
        assert!(matches!(
            rx.recv_timeout(Duration::ZERO),
            Err(RecvTimeoutError::Timeout)
        ));
        drop(cloned);
        assert!(matches!(
            rx.recv_timeout(Duration::ZERO),
            Err(RecvTimeoutError::Disconnected)
        ));
    }
}
