/// Axis-aligned rectangle in virtual desktop coordinates.
///
/// `x` and `y` may be negative when a monitor or window is positioned to the
/// left of or above the primary display.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Rect {
    /// Left edge in virtual desktop coordinates.
    pub x: i32,
    /// Top edge in virtual desktop coordinates.
    pub y: i32,
    /// Width in coordinate-space units.
    pub width: u32,
    /// Height in coordinate-space units.
    pub height: u32,
}

impl Rect {
    /// Creates a new rectangle from its top-left corner and dimensions.
    #[must_use]
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Returns `true` if either dimension is zero.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    /// Returns the exclusive right edge (`x + width`, saturating on overflow).
    #[must_use]
    pub const fn right(&self) -> i32 {
        self.x.saturating_add_unsigned(self.width)
    }

    /// Returns the exclusive bottom edge (`y + height`, saturating on overflow).
    #[must_use]
    pub const fn bottom(&self) -> i32 {
        self.y.saturating_add_unsigned(self.height)
    }

    /// Returns `true` if `(x, y)` lies inside `[self.x, self.right())` x
    /// `[self.y, self.bottom())`.
    #[must_use]
    pub const fn contains(&self, x: i32, y: i32) -> bool {
        if self.is_empty() {
            return false;
        }
        let x64 = x as i64;
        let y64 = y as i64;
        let left = self.x as i64;
        let top = self.y as i64;
        let right = left + self.width as i64;
        let bottom = top + self.height as i64;
        x64 >= left && x64 < right && y64 >= top && y64 < bottom
    }

    /// Translates coordinates local to this rectangle's top-left corner into
    /// global virtual desktop coordinates.
    #[must_use]
    pub const fn to_global(&self, local_x: i32, local_y: i32) -> (i32, i32) {
        (
            self.x.saturating_add(local_x),
            self.y.saturating_add(local_y),
        )
    }

    /// Translates global virtual desktop coordinates into coordinates local to
    /// this rectangle's top-left corner.
    #[must_use]
    pub const fn to_local(&self, global_x: i32, global_y: i32) -> (i32, i32) {
        (
            global_x.saturating_sub(self.x),
            global_y.saturating_sub(self.y),
        )
    }

    /// Returns the smallest rectangle that encloses both `self` and `other`.
    #[must_use]
    pub fn union(self, other: Self) -> Self {
        let min_x = i64::from(self.x).min(i64::from(other.x));
        let min_y = i64::from(self.y).min(i64::from(other.y));
        let max_x = (i64::from(self.x) + i64::from(self.width))
            .max(i64::from(other.x) + i64::from(other.width));
        let max_y = (i64::from(self.y) + i64::from(self.height))
            .max(i64::from(other.y) + i64::from(other.height));
        Self {
            x: i32::try_from(min_x).unwrap_or(i32::MIN),
            y: i32::try_from(min_y).unwrap_or(i32::MIN),
            width: u32::try_from(max_x - min_x).unwrap_or(u32::MAX),
            height: u32::try_from(max_y - min_y).unwrap_or(u32::MAX),
        }
    }

    /// Returns the overlapping rectangle between `self` and `other`, or `None`
    /// if they do not overlap with positive area.
    #[must_use]
    pub fn intersection(self, other: Self) -> Option<Self> {
        if self.is_empty() || other.is_empty() {
            return None;
        }
        let left = i64::from(self.x).max(i64::from(other.x));
        let top = i64::from(self.y).max(i64::from(other.y));
        let right = (i64::from(self.x) + i64::from(self.width))
            .min(i64::from(other.x) + i64::from(other.width));
        let bottom = (i64::from(self.y) + i64::from(self.height))
            .min(i64::from(other.y) + i64::from(other.height));
        if right <= left || bottom <= top {
            return None;
        }
        Some(Self {
            x: i32::try_from(left).ok()?,
            y: i32::try_from(top).ok()?,
            width: u32::try_from(right - left).ok()?,
            height: u32::try_from(bottom - top).ok()?,
        })
    }

    /// Returns the bounding rectangle enclosing all rectangles in `rects`, or
    /// `None` if `rects` is empty.
    #[must_use]
    pub fn bounding_box<I: IntoIterator<Item = Self>>(rects: I) -> Option<Self> {
        rects.into_iter().reduce(Self::union)
    }
}

#[cfg(test)]
mod tests {
    use super::Rect;

    #[test]
    fn rect_contains_and_transforms() {
        let left = Rect::new(-1920, 0, 1920, 1080);
        assert!(!left.is_empty());
        assert_eq!(left.right(), 0);
        assert_eq!(left.bottom(), 1080);
        assert!(left.contains(-1920, 0));
        assert!(left.contains(-1, 1079));
        assert!(!left.contains(0, 0));
        assert!(!left.contains(-1921, 0));
        assert!(!left.contains(-100, 1080));
        assert_eq!(left.to_global(500, 300), (-1420, 300));
        assert_eq!(left.to_local(-1420, 300), (500, 300));

        let empty = Rect::new(0, 0, 0, 100);
        assert!(empty.is_empty());
        assert!(!empty.contains(0, 0));
    }

    #[test]
    fn rect_union_bounding_box_and_intersection() {
        let primary = Rect::new(0, 0, 3840, 2160);
        let secondary = Rect::new(3840, -574, 1440, 2560);

        let virtual_bounds = Rect::bounding_box([primary, secondary]).unwrap();
        assert_eq!(virtual_bounds, Rect::new(0, -574, 5280, 2734));
        assert_eq!(Rect::bounding_box(std::iter::empty()), None);

        assert_eq!(primary.intersection(secondary), None);

        let across_seam = Rect::new(3740, 100, 200, 300);
        assert_eq!(
            primary.intersection(across_seam),
            Some(Rect::new(3740, 100, 100, 300))
        );
        assert_eq!(
            secondary.intersection(across_seam),
            Some(Rect::new(3840, 100, 100, 300))
        );
    }
}
