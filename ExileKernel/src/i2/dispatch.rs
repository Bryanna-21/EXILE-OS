//! I2 deliberately reuses the existing IRQ dispatch implementation.
use crate::irq::{HandlerResult,IrqTable,InterruptController,Outcome};
use crate::frame::TrapFrame;
pub fn dispatch<C:InterruptController>(table:&IrqTable,controller:&mut C,frame:&mut TrapFrame)->Outcome{crate::irq::dispatch_frame(table,controller,frame)}
pub fn handler_result(r:HandlerResult)->bool{matches!(r,HandlerResult::Handled)}
