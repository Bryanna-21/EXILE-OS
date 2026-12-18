#[cfg(test)]
use crate::irq::HandlerResult;

#[cfg(test)]
pub fn handled(_: u8, _: usize) -> HandlerResult {
    HandlerResult::Handled
}
#[cfg(test)]
pub fn unhandled(_: u8, _: usize) -> HandlerResult {
    HandlerResult::NotHandled
}
