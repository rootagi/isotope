use std::fmt;

use anstyle_parse::{DefaultCharAccumulator, Params, Parser, Perform};
use unicode_width::UnicodeWidthChar as _;

/// Represents a line segment (physical row) with its content and ANSI state
#[derive(Debug, Clone)]
pub struct LineSegment<'a> {
    /// Contiguous string content
    pub content: &'a str,
    /// Has a trailing crlf at the end of it
    pub ends_with_crlf: bool,
}

impl fmt::Display for LineSegment<'_> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        // To write without crlf, can simply write segment.content
        write!(f, "{}", self.content)?;
        if self.ends_with_crlf {
            write!(f, "\r\n")?;
        }
        Ok(())
    }
}

/// The parse events `split_into_line_segments` distinguishes. Everything the splitter cares about: printable characters
/// (visual width), CR, LF; every other action (SGR colors, cursor moves, OSC, …) merely extends the current segment byte
/// range.
enum SegmentEvent {
    Print(char),
    CarriageReturn,
    LineFeed,
    /// Any other complete escape/control action.
    Other,
}

/// `anstyle_parse::Perform` implementor that records the single event (if any) produced by the byte just fed to the
/// parser. The VTE state machine dispatches at most one action per input byte, so a one-slot buffer is sufficient. Print
/// events are dispatched on the *final* byte of a UTF-8 sequence; the char itself tells us how many bytes it spans.
#[derive(Default)]
struct EventCollector {
    event: Option<SegmentEvent>,
}

impl Perform for EventCollector {
    fn print(&mut self, c: char) {
        self.event = Some(SegmentEvent::Print(c));
    }

    fn execute(&mut self, byte: u8) {
        self.event = Some(match byte {
            b'\r' => SegmentEvent::CarriageReturn,
            b'\n' => SegmentEvent::LineFeed,
            _ => SegmentEvent::Other,
        });
    }

    fn csi_dispatch(&mut self, _: &Params, _: &[u8], _: bool, _: u8) {
        self.event = Some(SegmentEvent::Other);
    }

    fn esc_dispatch(&mut self, _: &[u8], _: bool, _: u8) {
        self.event = Some(SegmentEvent::Other);
    }

    fn osc_dispatch(&mut self, _: &[&[u8]], _: bool) {
        self.event = Some(SegmentEvent::Other);
    }

    fn hook(&mut self, _: &Params, _: &[u8], _: bool, _: u8) {
        self.event = Some(SegmentEvent::Other);
    }

    fn put(&mut self, _: u8) {
        self.event = Some(SegmentEvent::Other);
    }

    fn unhook(&mut self) {
        self.event = Some(SegmentEvent::Other);
    }
}

