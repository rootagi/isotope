// Adapted from grok-build (https://github.com/xai-org/grok-build) under Apache-2.0.
// Modifications: lightweight Unicode BiDi visual-order formatter for ISOTOPE chat messages.

//! Unicode Bidirectional (BiDi) visual reordering helper for mixed LTR/RTL chat text.

use unicode_bidi::BidiInfo;
use unicode_bidi_mirroring::get_mirrored;

