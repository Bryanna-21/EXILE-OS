use crate::irq::HandlerResult;
pub type Handler = fn(vector: u8, cookie: usize) -> HandlerResult;
