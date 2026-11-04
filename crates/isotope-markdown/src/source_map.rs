//! Source mapping for rendered markdown back to original source.
//!
//! Used for copy-paste operations: when the user selects rendered text, we can look up the corresponding original markdown source.

use std::ops::Range;

