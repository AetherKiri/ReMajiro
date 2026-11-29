use vm::host::{HotspotEvent, PointerButton};

type Point = (i32, i32);

fn distance(a: Point, b: Point) -> u32 {
    a.0.abs_diff(b.0).max(a.1.abs_diff(b.1))
}

fn emit(events: &mut Vec<HotspotEvent>, hash: u32, args: &[i32]) {
    if hash != 0 {
        events.push(HotspotEvent {
            callback_hash: hash,
            args: args.to_vec(),
        });
    }
}

#[derive(Default)]
struct Button {
    held: bool,
    previously_held: bool,
    origin: Point,
    previous_press: Option<(u32, Point)>,
    pending_single: Option<u32>,
    pending_double: bool,
    dragging: bool,
    released_drag: bool,
}

impl Button {
    fn update(&mut self, pressed: bool, point: Point, now: u32, double_click_ms: u32) {
        if self.held == pressed {
            return;
        }
        self.held = pressed;
        if pressed {
            self.origin = point;
            self.pending_double = self.previous_press.is_some_and(|(time, pos)| {
                now.wrapping_sub(time) <= double_click_ms && distance(point, pos) <= 2
            });
            if self.pending_double {
                self.previous_press = None;
                self.pending_single = None;
            } else {
                self.previous_press = Some((now, point));
                self.pending_single = Some(now);
            }
        } else if self.dragging {
            self.released_drag = true;
            self.dragging = false;
        }
    }

    fn poll(
        &mut self,
        callbacks: &[u32; 7],
        point: Point,
        now: u32,
        events: &mut Vec<HotspotEvent>,
    ) {
        let xy = [point.1, point.0];
        if self.held && !self.previously_held {
            emit(events, callbacks[0], &xy);
        }
        if std::mem::take(&mut self.pending_double) {
            emit(events, callbacks[2], &xy);
        } else if self
            .pending_single
            .is_some_and(|time| now.wrapping_sub(time) > 250 || distance(self.origin, point) > 8)
        {
            self.pending_single = None;
            if self.held {
                self.dragging = true;
                self.previous_press = None;
                emit(events, callbacks[3], &xy);
            } else {
                emit(events, callbacks[1], &[self.origin.1, self.origin.0]);
            }
        } else if self.dragging {
            emit(events, callbacks[4], &xy);
        }
        if std::mem::take(&mut self.released_drag) {
            emit(events, callbacks[5], &xy);
        }
        self.previously_held = self.held;
    }
}

#[derive(Default)]
pub(super) struct MouseCapture {
    pub(super) active: bool,
    pub(super) callbacks: [u32; 3],
    pub(super) button_callbacks: [[u32; 7]; 2],
    previous: Option<Point>,
    buttons: [Button; 2],
    cancel: bool,
    double_click_ms: u32,
}

impl MouseCapture {
    pub(super) fn start(&mut self, callbacks: [u32; 3], double_click_ms: u32) {
        *self = Self {
            active: true,
            callbacks,
            button_callbacks: self.button_callbacks,
            double_click_ms,
            ..Self::default()
        };
    }

    pub(super) fn update(&mut self, input: PointerButton, pressed: bool, point: Point, now: u32) {
        if !self.active {
            return;
        }
        let index = match input {
            PointerButton::Left => 0,
            PointerButton::Right => 1,
            PointerButton::Middle => return,
        };
        self.buttons[index].update(pressed, point, now, self.double_click_ms);
        if self.buttons.iter().all(|b| b.held) {
            self.cancel = true;
        }
    }

    pub(super) fn cancel(&mut self) {
        self.cancel = true;
    }

    pub(super) fn poll(&mut self, point: Point, now: u32, wheel: i32) -> Vec<HotspotEvent> {
        let mut events = Vec::new();
        if !self.active {
            return events;
        }
        if wheel != 0 {
            emit(&mut events, self.callbacks[2], &[wheel, point.1, point.0]);
        }
        if std::mem::take(&mut self.cancel) {
            for (button, callbacks) in self.buttons.iter().zip(&self.button_callbacks) {
                if button.dragging || button.released_drag {
                    emit(
                        &mut events,
                        callbacks[6],
                        &[button.origin.1, button.origin.0],
                    );
                }
            }
            self.buttons = Default::default();
            self.previous = None;
        } else {
            for (button, callbacks) in self.buttons.iter_mut().zip(&self.button_callbacks) {
                button.poll(callbacks, point, now, &mut events);
            }
        }
        let args = [
            self.buttons[1].held as i32,
            self.buttons[0].held as i32,
            point.1,
            point.0,
        ];
        if self.previous != Some(point) {
            emit(&mut events, self.callbacks[1], &args);
        }
        emit(&mut events, self.callbacks[0], &args);
        self.previous = Some(point);
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn hashes(events: Vec<HotspotEvent>) -> Vec<u32> {
        events
            .into_iter()
            .map(|event| event.callback_hash)
            .collect()
    }
    #[test]
    fn delayed_click_double_drag_and_cancellation_are_distinct() {
        let mut capture = MouseCapture::default();
        capture.start([0, 8, 9], 500);
        capture.button_callbacks[0] = [1, 2, 3, 4, 5, 6, 7];
        capture.button_callbacks[1] = [11, 12, 13, 14, 15, 16, 17];
        let pos = (10, 20);
        capture.update(PointerButton::Left, true, pos, 10);
        let events = capture.poll(pos, 10, 2);
        assert_eq!(events[0].args, [2, 20, 10]);
        assert_eq!(events[2].args, [0, 1, 20, 10]);
        assert_eq!(hashes(events), [9, 1, 8]);
        capture.update(PointerButton::Left, false, pos, 20);
        assert!(capture.poll(pos, 260, 0).is_empty());
        assert_eq!(hashes(capture.poll(pos, 261, 0)), [2]);
        capture.update(PointerButton::Right, true, pos, 1000);
        capture.update(PointerButton::Right, false, pos, 1005);
        capture.update(PointerButton::Right, true, pos, 1020);
        assert_eq!(hashes(capture.poll(pos, 1020, 0)), [11, 13]);
        capture.update(PointerButton::Right, false, pos, 1025);
        assert!(capture.poll(pos, 1320, 0).is_empty());
        capture.update(PointerButton::Left, true, pos, 1600);
        capture.poll(pos, 1600, 0);
        assert_eq!(hashes(capture.poll((19, 20), 1601, 0)), [4, 8]);
        assert_eq!(hashes(capture.poll((19, 20), 1602, 0)), [5]);
        capture.update(PointerButton::Left, false, (19, 20), 1603);
        assert_eq!(hashes(capture.poll((19, 20), 1603, 0)), [6]);
        capture.update(PointerButton::Right, true, pos, 2600);
        capture.poll(pos, 2601, 0);
        assert_eq!(hashes(capture.poll(pos, 2851, 0)), [14]);
        capture.update(PointerButton::Left, true, pos, 2900);
        assert_eq!(hashes(capture.poll(pos, 2901, 0)), [17, 8]);
    }
}
