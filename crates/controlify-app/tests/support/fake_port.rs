//! A `RuntimePort` that records commands and hands out queued frames.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use controlify_app::runtime::RuntimeCommand;
use controlify_app::ui::model::RuntimePort;
use controlify_platform::jpeg::Bgra;

#[derive(Clone, Default)]
pub struct FakePort {
    pub commands: Rc<RefCell<Vec<RuntimeCommand>>>,
    pub frames: Rc<RefCell<VecDeque<Bgra>>>,
}

impl FakePort {
    pub fn sent(&self) -> Vec<RuntimeCommand> {
        self.commands.borrow().clone()
    }
}

impl RuntimePort for FakePort {
    fn send(&self, cmd: RuntimeCommand) {
        self.commands.borrow_mut().push(cmd);
    }

    fn take_frame(&self) -> Option<Bgra> {
        self.frames.borrow_mut().pop_front()
    }
}
