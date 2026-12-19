use super::masks::{SUBPIXEL_COLUMNS, SUBPIXEL_ROWS};

use Shape::{
    BottomEighths, LeftEighths, LowerLeft, LowerRight, UpperLeft, UpperLeftAndLowerRight,
    UpperRight,
};

pub(super) const UPPER_HALF_BLOCK: char = '▀';
pub(super) const LOWER_HALF_BLOCK: char = '▄';

/// Palette in selection order. Prefer the familiar half block on ties, including solid cells.
pub(super) const GLYPHS: &[(char, Shape)] = &[
    (LOWER_HALF_BLOCK, BottomEighths(4)),
    ('▁', BottomEighths(1)),
    ('▂', BottomEighths(2)),
    ('▃', BottomEighths(3)),
    ('▅', BottomEighths(5)),
    ('▆', BottomEighths(6)),
    ('▇', BottomEighths(7)),
    ('▉', LeftEighths(7)),
    ('▊', LeftEighths(6)),
    ('▋', LeftEighths(5)),
    ('▌', LeftEighths(4)),
    ('▍', LeftEighths(3)),
    ('▎', LeftEighths(2)),
    ('▏', LeftEighths(1)),
    ('▖', LowerLeft),
    ('▗', LowerRight),
    ('▘', UpperLeft),
    ('▚', UpperLeftAndLowerRight),
    ('▝', UpperRight),
];

pub(super) enum Shape {
    BottomEighths(usize),
    LeftEighths(usize),
    LowerLeft,
    LowerRight,
    UpperLeft,
    UpperLeftAndLowerRight,
    UpperRight,
}

impl Shape {
    /// Covered samples contribute to the foreground color; the rest contribute
    /// to the background. The sample grid starts at the top left of the cell.
    pub(super) fn covers(&self, row: usize, column: usize) -> bool {
        let rows = SUBPIXEL_ROWS as usize;
        let columns = SUBPIXEL_COLUMNS as usize;
        let rows_from_bottom = rows - row - 1;
        let bottom = rows_from_bottom < rows / 2;
        let left = column < columns / 2;

        match *self {
            BottomEighths(eighths) => rows_from_bottom < rows * eighths / 8,
            LeftEighths(eighths) => column < columns * eighths / 8,
            LowerLeft => bottom && left,
            LowerRight => bottom && !left,
            UpperLeft => !bottom && left,
            UpperLeftAndLowerRight => bottom ^ left,
            UpperRight => !bottom && !left,
        }
    }
}
