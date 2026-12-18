//! U4 error type. Every variant names one violated precondition; none is a catch-all.
use crate::u2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// A page-fault error code has bits set that the architecture does not define.
    BadErrorCode,
    /// A required object has zero length, is misaligned, wraps, or is not in the kernel half.
    BadObject,
    /// Two trap-related objects overlap.
    Overlap,
    /// An object lies outside the kernel image data the layout allows it in.
    OutsideImage,
    /// A page the trap path needs is not mapped in the live tables.
    NotMapped,
    /// A page is mapped but with permissions the trap path must not tolerate.
    BadPermissions,
    /// A handler address is not inside the kernel text segment.
    HandlerOutsideText,
    /// The handler table is malformed (wrong length or a zero entry).
    HandlerTable,
    /// The live page-table walk itself failed (corrupt entry, unreadable memory).
    Walk(u2::Error),
    /// The bring-up state machine was driven out of order.
    BadTransition,
    /// Bring-up was attempted before U2 reported an active, verified kernel root.
    NotActive,
}

impl From<u2::Error> for Error {
    fn from(e: u2::Error) -> Self {
        match e {
            u2::Error::NotMapped => Error::NotMapped,
            other => Error::Walk(other),
        }
    }
}

impl Error {
    pub const fn as_str(self) -> &'static str {
        match self {
            Error::BadErrorCode => "bad page-fault error code",
            Error::BadObject => "bad trap object",
            Error::Overlap => "trap objects overlap",
            Error::OutsideImage => "trap object outside image",
            Error::NotMapped => "trap page not mapped",
            Error::BadPermissions => "trap page has wrong permissions",
            Error::HandlerOutsideText => "handler outside text",
            Error::HandlerTable => "bad handler table",
            Error::Walk(_) => "page walk failed",
            Error::BadTransition => "bad bring-up transition",
            Error::NotActive => "kernel root not active",
        }
    }
}
