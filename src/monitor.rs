use crate::FrameReceiver;
use image::{
    RgbaImage,
    imageops::{FilterType, crop_imm, replace, resize},
};

#[cfg(any(target_os = "macos", target_os = "windows"))]
use crate::HdrImage;
#[cfg(any(target_os = "macos", target_os = "windows"))]
use crate::video_recorder::VideoRecorderOptions;
use crate::{
    Rect, VideoRecorder,
    error::{XCapError, XCapResult},
    platform::impl_monitor::ImplMonitor,
};

#[derive(Debug, Clone)]
pub struct Monitor {
    pub(crate) impl_monitor: ImplMonitor,
}

impl Monitor {
    pub(crate) fn new(impl_monitor: ImplMonitor) -> Monitor {
        Monitor { impl_monitor }
    }
}

impl Monitor {
    /// Returns all active monitors, with the primary monitor first when known.
    pub fn all() -> XCapResult<Vec<Monitor>> {
        let mut monitors: Vec<Monitor> =
            ImplMonitor::all()?.into_iter().map(Monitor::new).collect();
        monitors.sort_by_key(|m| !m.is_primary().unwrap_or(false));

        Ok(monitors)
    }

    /// Returns the primary (main) monitor, or the first active monitor when
    /// the platform cannot report primary status.
    pub fn primary() -> XCapResult<Monitor> {
        let monitors = Self::all()?;
        monitors
            .into_iter()
            .next()
            .ok_or_else(|| XCapError::new("No active monitors found"))
    }

    /// Finds an active monitor by its [`Monitor::id`].
    pub fn from_id(id: u32) -> XCapResult<Monitor> {
        for monitor in Self::all()? {
            if monitor.id()? == id {
                return Ok(monitor);
            }
        }
        Err(XCapError::new(format!("Monitor with id {id} not found")))
    }

    pub fn from_point(x: i32, y: i32) -> XCapResult<Monitor> {
        let impl_monitor = ImplMonitor::from_point(x, y)?;

        Ok(Monitor::new(impl_monitor))
    }

    /// Returns the bounding [`Rect`] enclosing all active monitors in virtual
    /// desktop coordinates.
    pub fn virtual_display() -> XCapResult<Rect> {
        let monitors = Self::all()?;
        let mut rects = Vec::with_capacity(monitors.len());
        for monitor in &monitors {
            let bounds = monitor.bounds()?;
            if !bounds.is_empty() {
                rects.push(bounds);
            }
        }
        Rect::bounding_box(rects).ok_or_else(|| XCapError::new("No active monitors found"))
    }

    /// Captures all active monitors and composites them into a single
    /// [`RgbaImage`] covering [`Monitor::virtual_display`].
    ///
    /// Areas outside any monitor (for example, gaps in asymmetric multi-monitor
    /// arrangements) are left transparent (`[0, 0, 0, 0]`). Each pixel `(px, py)`
    /// corresponds to virtual desktop coordinate `(virtual_bounds.x + px,
    /// virtual_bounds.y + py)`.
    pub fn capture_all() -> XCapResult<RgbaImage> {
        let monitors = Self::all()?;
        let mut entries = Vec::with_capacity(monitors.len());
        for monitor in monitors {
            let bounds = monitor.bounds()?;
            if !bounds.is_empty() {
                entries.push((bounds, monitor));
            }
        }

        let virtual_bounds = Rect::bounding_box(entries.iter().map(|(bounds, _)| *bounds))
            .ok_or_else(|| XCapError::new("No active monitors found"))?;

        let mut pieces = Vec::with_capacity(entries.len());
        for (bounds, monitor) in entries {
            let image = monitor.capture_image()?;
            pieces.push((bounds, image));
        }

        composite_captures(virtual_bounds, pieces)
    }

    /// Captures an arbitrary rectangle `(x, y, width, height)` in global
    /// virtual desktop coordinates, even when the rectangle spans multiple
    /// monitors or uses negative coordinates.
    ///
    /// Only monitors overlapping the requested rectangle are captured. Areas
    /// inside the requested rectangle that do not belong to any monitor are
    /// left transparent (`[0, 0, 0, 0]`).
    pub fn capture_virtual_region(
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> XCapResult<RgbaImage> {
        let target = Rect::new(x, y, width, height);
        if target.is_empty() {
            return Err(XCapError::InvalidCaptureRegion(format!(
                "Region ({x}, {y}, {width}, {height}) must have positive dimensions"
            )));
        }

        let monitors = Self::all()?;
        let mut pieces = Vec::new();
        for monitor in monitors {
            let bounds = monitor.bounds()?;
            let Some(overlap) = bounds.intersection(target) else {
                continue;
            };
            let local_x = u32::try_from(i64::from(overlap.x) - i64::from(bounds.x))
                .map_err(|_| XCapError::InvalidCaptureRegion("Negative local x offset".into()))?;
            let local_y = u32::try_from(i64::from(overlap.y) - i64::from(bounds.y))
                .map_err(|_| XCapError::InvalidCaptureRegion("Negative local y offset".into()))?;
            let image = monitor.capture_region(local_x, local_y, overlap.width, overlap.height)?;
            pieces.push((overlap, image));
        }

        if pieces.is_empty() {
            return Err(XCapError::InvalidCaptureRegion(format!(
                "Region ({x}, {y}, {width}, {height}) does not intersect any active monitor"
            )));
        }

        composite_captures(target, pieces)
    }
}

impl Monitor {
    /// Unique identifier associated with the screen.
    pub fn id(&self) -> XCapResult<u32> {
        self.impl_monitor.id()
    }
    /// The display name
    pub fn name(&self) -> XCapResult<String> {
        self.impl_monitor.name()
    }
    /// The display friendly name
    pub fn friendly_name(&self) -> XCapResult<String> {
        self.impl_monitor.friendly_name()
    }
    /// The screen x coordinate.
    pub fn x(&self) -> XCapResult<i32> {
        self.impl_monitor.x()
    }
    /// The screen y coordinate.
    pub fn y(&self) -> XCapResult<i32> {
        self.impl_monitor.y()
    }
    /// Screen width in monitor units, which can be logical units on Linux.
    pub fn width(&self) -> XCapResult<u32> {
        self.impl_monitor.width()
    }
    /// Screen height in monitor units, which can be logical units on Linux.
    pub fn height(&self) -> XCapResult<u32> {
        self.impl_monitor.height()
    }
    /// Bounding rectangle of this monitor in virtual desktop coordinates.
    pub fn bounds(&self) -> XCapResult<Rect> {
        Ok(Rect::new(
            self.x()?,
            self.y()?,
            self.width()?,
            self.height()?,
        ))
    }
    /// Returns `true` if global virtual desktop point `(x, y)` lies inside
    /// this monitor.
    pub fn contains(&self, x: i32, y: i32) -> XCapResult<bool> {
        Ok(self.bounds()?.contains(x, y))
    }
    /// Translates monitor-local coordinates into global virtual desktop
    /// coordinates.
    pub fn to_global(&self, local_x: i32, local_y: i32) -> XCapResult<(i32, i32)> {
        Ok(self.bounds()?.to_global(local_x, local_y))
    }
    /// Translates global virtual desktop coordinates into monitor-local
    /// coordinates.
    pub fn to_local(&self, global_x: i32, global_y: i32) -> XCapResult<(i32, i32)> {
        Ok(self.bounds()?.to_local(global_x, global_y))
    }
    /// Can be 0, 90, 180, 270, represents screen rotation in clock-wise degrees.
    pub fn rotation(&self) -> XCapResult<f32> {
        self.impl_monitor.rotation()
    }
    /// Output device's pixel scale factor.
    pub fn scale_factor(&self) -> XCapResult<f32> {
        self.impl_monitor.scale_factor()
    }
    /// The screen refresh rate.
    pub fn frequency(&self) -> XCapResult<f32> {
        self.impl_monitor.frequency()
    }
    /// Whether the screen is the main screen
    pub fn is_primary(&self) -> XCapResult<bool> {
        self.impl_monitor.is_primary()
    }

    /// Whether the screen is builtin
    pub fn is_builtin(&self) -> XCapResult<bool> {
        self.impl_monitor.is_builtin()
    }
}

impl Monitor {
    /// Capture an image of the monitor.
    ///
    /// On Wayland, capture follows the selected output after layout changes.
    /// If the output disappears, enumerate monitors again before retrying.
    pub fn capture_image(&self) -> XCapResult<RgbaImage> {
        self.impl_monitor.capture_image()
    }

    /// Capture a rectangle relative to the monitor origin, in the same units
    /// as [Self::width] and [Self::height]. Scaling can change the image size.
    /// On Wayland the bounds are checked against the current output layout.
    pub fn capture_region(&self, x: u32, y: u32, width: u32, height: u32) -> XCapResult<RgbaImage> {
        self.impl_monitor.capture_region(x, y, width, height)
    }

    /// Capture the monitor as half-float scRGB pixels.
    ///
    /// On macOS, this requires Apple Silicon and macOS 15 or later.
    /// On Windows, this uses DXGI even when the `wgc` feature is enabled.
    /// The method can return [`crate::XCapError::NotSupported`] when the backend
    /// cannot provide HDR pixels.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    pub fn capture_image_hdr(&self) -> XCapResult<HdrImage> {
        self.impl_monitor.capture_image_hdr()
    }

    /// Capture an HDR monitor image with SDR RGBA and BGRA previews.
    ///
    /// Available on Apple Silicon Macs with macOS 15 or later and on Windows.
    /// Windows uses DXGI, including when the `wgc` feature is enabled.
    /// Both platforms return the same HDR image, RGBA preview, BGRA bytes, and
    /// highlight flag. Windows generates the SDR preview from the decoded HDR
    /// image, while macOS creates it during pixel conversion.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    pub fn capture_image_hdr_with_preview(&self) -> XCapResult<crate::HdrCapture> {
        self.impl_monitor.capture_image_hdr_with_preview()
    }

    /// Create a video recorder and its frame receiver.
    ///
    /// On KDE Wayland, creation uses KWin directly and requires native screencast authorization.
    /// On GNOME Wayland, creation uses Mutter directly and requires access to its ScreenCast API.
    /// On COSMIC Wayland, an available native output capture interface and a dedicated
    /// connection allow recording the selected monitor directly at up to 30 FPS.
    /// Native COSMIC capture begins in the background after starting the recorder.
    /// If capture fails, the receiver reports disconnection and the recorder can be restarted.
    /// The Wayland portal path requests screen sharing when creating the recorder.
    /// The first request usually prompts the user to select and share the monitor.
    /// Stopping and restarting the same recorder reuses the existing portal session.
    pub fn video_recorder(&self) -> XCapResult<(VideoRecorder, FrameReceiver)> {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            self.video_recorder_with_options(VideoRecorderOptions::default())
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            let (impl_video_recorder, receiver) = self.impl_monitor.video_recorder()?;
            Ok((VideoRecorder::new(impl_video_recorder), receiver))
        }
    }

    /// Create a video recorder with a region, frame-rate cap and cursor options.
    ///
    /// Only macOS and Windows implement the options; the other platforms keep
    /// the plain [`Self::video_recorder`]. The cursor options are macOS-only;
    /// Windows duplication does not include the cursor.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    pub fn video_recorder_with_options(
        &self,
        options: VideoRecorderOptions,
    ) -> XCapResult<(VideoRecorder, FrameReceiver)> {
        let fps_cap = options.frame_rate_cap();
        self.video_recorder_with_frame_rate(options, Some(fps_cap))
    }

    /// Create a video recorder without an xcap frame-rate cap.
    ///
    /// This overrides `options.fps`. On macOS, ScreenCaptureKit uses its
    /// maximum supported frame rate. DXGI uses the desktop update cadence. WGC
    /// requests a 1 ms minimum update interval where supported and otherwise
    /// uses the system default. Actual delivery depends on screen updates and
    /// how fast frames can be captured and consumed.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    pub fn video_recorder_with_native_fps(
        &self,
        options: VideoRecorderOptions,
    ) -> XCapResult<(VideoRecorder, FrameReceiver)> {
        self.video_recorder_with_frame_rate(options, None)
    }

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    fn video_recorder_with_frame_rate(
        &self,
        options: VideoRecorderOptions,
        fps_cap: Option<u32>,
    ) -> XCapResult<(VideoRecorder, FrameReceiver)> {
        let (impl_video_recorder, receiver) = self.impl_monitor.video_recorder(options, fps_cap)?;
        Ok((VideoRecorder::new(impl_video_recorder), receiver))
    }
}

fn composite_captures(canvas_rect: Rect, pieces: Vec<(Rect, RgbaImage)>) -> XCapResult<RgbaImage> {
    if canvas_rect.is_empty() {
        return Err(XCapError::InvalidCaptureRegion(
            "Composite canvas must have positive dimensions".into(),
        ));
    }

    let mut canvas = RgbaImage::new(canvas_rect.width, canvas_rect.height);

    for (piece_rect, image) in pieces {
        let Some(overlap) = canvas_rect.intersection(piece_rect) else {
            continue;
        };

        let normalized = if image.width() != piece_rect.width || image.height() != piece_rect.height
        {
            resize(
                &image,
                piece_rect.width,
                piece_rect.height,
                FilterType::Triangle,
            )
        } else {
            image
        };

        let dst_x = i64::from(overlap.x) - i64::from(canvas_rect.x);
        let dst_y = i64::from(overlap.y) - i64::from(canvas_rect.y);

        if overlap == piece_rect {
            replace(&mut canvas, &normalized, dst_x, dst_y);
        } else {
            let src_x = (i64::from(overlap.x) - i64::from(piece_rect.x)) as u32;
            let src_y = (i64::from(overlap.y) - i64::from(piece_rect.y)) as u32;
            let cropped = crop_imm(&normalized, src_x, src_y, overlap.width, overlap.height);
            replace(&mut canvas, &*cropped, dst_x, dst_y);
        }
    }

    Ok(canvas)
}

#[cfg(test)]
mod tests {
    use crate::XCapError;

    use super::*;

    #[test]
    fn test_composite_captures_asymmetric_layout() {
        // Primary 4x4 at (0, 0) + secondary 2x6 at (4, -2) -> virtual (0, -2, 6, 6).
        let primary_rect = Rect::new(0, 0, 4, 4);
        let secondary_rect = Rect::new(4, -2, 2, 6);
        let virtual_rect = Rect::bounding_box([primary_rect, secondary_rect]).unwrap();
        assert_eq!(virtual_rect, Rect::new(0, -2, 6, 6));

        let primary_img = RgbaImage::from_pixel(4, 4, image::Rgba([255, 0, 0, 255]));
        // Simulate a 2x Retina capture on the secondary monitor to verify scaling.
        let secondary_img = RgbaImage::from_pixel(4, 12, image::Rgba([0, 255, 0, 255]));

        let canvas = composite_captures(
            virtual_rect,
            vec![(primary_rect, primary_img), (secondary_rect, secondary_img)],
        )
        .unwrap();

        assert_eq!(canvas.dimensions(), (6, 6));
        // Dead zone above primary monitor at global (1, -1) -> canvas (1, 1)
        assert_eq!(*canvas.get_pixel(1, 1), image::Rgba([0, 0, 0, 0]));
        // Primary monitor pixel at global (0, 0) -> canvas (0, 2)
        assert_eq!(*canvas.get_pixel(0, 2), image::Rgba([255, 0, 0, 255]));
        assert_eq!(*canvas.get_pixel(3, 5), image::Rgba([255, 0, 0, 255]));
        // Secondary monitor pixel at global (4, -2) -> canvas (4, 0)
        assert_eq!(*canvas.get_pixel(4, 0), image::Rgba([0, 255, 0, 255]));
        assert_eq!(*canvas.get_pixel(5, 5), image::Rgba([0, 255, 0, 255]));
    }

    #[test]
    fn test_capture_region_out_of_bounds() {
        let monitors = Monitor::all().unwrap();
        let monitor = &monitors[0]; // Get first monitor

        // Try to capture a region that extends beyond monitor bounds
        let x = monitor.width().unwrap() / 2;
        let y = monitor.height().unwrap() / 2;
        let width = monitor.width().unwrap();
        let height = monitor.height().unwrap();

        let result = monitor.capture_region(x, y, width, height);

        match result {
            Err(XCapError::InvalidCaptureRegion(_)) => (),
            _ => panic!("Expected InvalidCaptureRegion error"),
        }
    }

    #[test]
    fn test_virtual_display_and_monitor_lookup() {
        let monitors = Monitor::all().unwrap();
        assert!(!monitors.is_empty());

        let primary = Monitor::primary().unwrap();
        assert_eq!(primary.id().unwrap(), monitors[0].id().unwrap());

        let virtual_bounds = Monitor::virtual_display().unwrap();
        assert!(!virtual_bounds.is_empty());

        for monitor in &monitors {
            let id = monitor.id().unwrap();
            let by_id = Monitor::from_id(id).unwrap();
            assert_eq!(by_id.id().unwrap(), id);

            let bounds = monitor.bounds().unwrap();
            assert!(!bounds.is_empty());
            assert!(virtual_bounds.contains(bounds.x, bounds.y));
            assert!(virtual_bounds.contains(bounds.right() - 1, bounds.bottom() - 1));

            let (cx, cy) = monitor
                .to_global((bounds.width / 2) as i32, (bounds.height / 2) as i32)
                .unwrap();
            assert!(monitor.contains(cx, cy).unwrap());
            assert_eq!(
                monitor.to_local(cx, cy).unwrap(),
                ((bounds.width / 2) as i32, (bounds.height / 2) as i32)
            );

            let from_pt = Monitor::from_point(cx, cy).unwrap();
            assert_eq!(from_pt.id().unwrap(), id);
        }
    }

    #[test]
    fn test_capture_virtual_region_and_validation() {
        assert!(matches!(
            Monitor::capture_virtual_region(0, 0, 0, 100),
            Err(XCapError::InvalidCaptureRegion(_))
        ));
        assert!(matches!(
            Monitor::capture_virtual_region(0, 0, 100, 0),
            Err(XCapError::InvalidCaptureRegion(_))
        ));

        let virtual_bounds = Monitor::virtual_display().unwrap();
        assert!(matches!(
            Monitor::capture_virtual_region(
                virtual_bounds.right() + 1000,
                virtual_bounds.y,
                10,
                10
            ),
            Err(XCapError::InvalidCaptureRegion(_))
        ));

        let monitors = Monitor::all().unwrap();
        for monitor in &monitors {
            let bounds = monitor.bounds().unwrap();
            let region_w = bounds.width.min(64);
            let region_h = bounds.height.min(64);
            let (gx, gy) = monitor.to_global(0, 0).unwrap();
            let img = Monitor::capture_virtual_region(gx, gy, region_w, region_h).unwrap();
            assert_eq!(img.dimensions(), (region_w, region_h));
        }
    }

    #[test]
    fn test_capture_all_matches_virtual_display() {
        let virtual_bounds = Monitor::virtual_display().unwrap();
        let img = Monitor::capture_all().unwrap();
        assert_eq!(
            img.dimensions(),
            (virtual_bounds.width, virtual_bounds.height)
        );
    }
}
