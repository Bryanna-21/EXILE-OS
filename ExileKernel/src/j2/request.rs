use crate::irq::Handler;
#[derive(Clone, Copy)]
pub struct BindRequest {
    pub handler: Handler,
    pub cookie: usize,
}
