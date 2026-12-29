//! GPUI measures a glyph with its font as loaded, at 16 points, and draws it at the size asked for. A font with an optical
//! size axis (the system's, New York, Inter) has other shapes there, and what sticks out of the measured box is cut off.
//! GPUI takes any platform and text system: these are its own ones for the Mac, but for the box, taken from the glyph drawn.
use futures::channel::oneshot;
use gpui_kit::*;
use smallvec::SmallVec;
use std::borrow::Cow;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

pub fn application() -> Application {
    let gpui = gpui_kit::platform::current_platform(false);
    let text = Arc::new(WholeGlyphs { gpui: gpui.text_system(), drawn: Mutex::default() });
    Application::with_platform(Rc::new(Mac { gpui, text }))
}

struct Mac {
    gpui: Rc<dyn Platform>,
    text: Arc<WholeGlyphs>,
}

struct WholeGlyphs {
    gpui: Arc<dyn PlatformTextSystem>,
    /// The glyph measured last: GPUI asks for its picture next.
    drawn: Mutex<Option<Drawn>>,
}

struct Drawn {
    params: RenderGlyphParams,
    bounds: Bounds<DevicePixels>,
    alpha: Vec<u8>,
}

/// GPUI measures at this size, so up to it the box is right.
const MEASURED_AT: Pixels = px(16.);
/// How far around GPUI's box to look for ink, in ems: letters need up to 0.07, some rare glyphs 0.3.
const NEAR: f32 = 0.1;
const FAR: f32 = 0.5;

impl WholeGlyphs {
    /// The glyph in a box that holds all of its ink and an empty pixel around it; `None` where GPUI's own box will do.
    fn draw(&self, params: &RenderGlyphParams, bounds: Bounds<DevicePixels>) -> Option<Drawn> {
        // A glyph without ink (a space) has a box of nothing but GPUI's pixel around it.
        let blank = bounds.size.width.0 <= 2 || bounds.size.height.0 <= 2;
        if params.is_emoji || params.font_size <= MEASURED_AT || blank {
            return None;
        }
        let em = f32::from(params.font_size) * params.scale_factor;
        let within = |ems: f32| self.draw_within(params, bounds.dilate(DevicePixels((em * ems).ceil() as i32)));
        match within(NEAR)? {
            (_, true) => within(FAR).map(|(drawn, _)| drawn),
            (drawn, false) => Some(drawn),
        }
    }

    /// Also whether ink touches the edge of `wide`, so some may lie outside it.
    fn draw_within(&self, params: &RenderGlyphParams, wide: Bounds<DevicePixels>) -> Option<(Drawn, bool)> {
        let (size, alpha) = self.gpui.rasterize_glyph(params, wide).ok()?;
        let (width, height) = (size.width.0 as usize, size.height.0 as usize);
        if alpha.len() != width * height {
            return None;
        }
        let blank = vec![0; width];
        let inked = |row: &[u8]| row != blank;
        let top = alpha.chunks_exact(width).position(inked)?;
        let bottom = alpha.chunks_exact(width).rposition(inked)? + 1;
        let (mut left, mut right) = (width, 0);
        for row in alpha.chunks_exact(width).take(bottom).skip(top) {
            // Only beyond what is found already: this runs for every new letter of every size Zoom draws.
            left = row[..left].iter().position(|&a| a != 0).unwrap_or(left);
            right += row[right..].iter().rposition(|&a| a != 0).map_or(0, |last| last + 1);
        }
        let cut = left == 0 || top == 0 || right == width || bottom == height;
        let (left, top) = (left.saturating_sub(1), top.saturating_sub(1));
        let (right, bottom) = ((right + 1).min(width), (bottom + 1).min(height));
        let rows: Vec<&[u8]> = alpha.chunks_exact(width).take(bottom).skip(top).map(|row| &row[left..right]).collect();
        let alpha = rows.concat();
        let at = |x: usize, y: usize| wide.origin + point(DevicePixels(x as i32), DevicePixels(y as i32));
        Some((Drawn { params: params.clone(), bounds: Bounds::from_corners(at(left, top), at(right, bottom)), alpha }, cut))
    }

    fn drawn(&self) -> std::sync::MutexGuard<'_, Option<Drawn>> {
        self.drawn.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

macro_rules! as_gpui {
    ($(fn $name:ident($($arg:ident: $ty:ty),*) $(-> $out:ty)?;)*) => {
        $(fn $name(&self, $($arg: $ty),*) $(-> $out)? {
            self.gpui.$name($($arg),*)
        })*
    };
}

// The lint names a method a later GPUI adds with a default, which would silently stop reaching GPUI's own.
#[warn(clippy::missing_trait_methods)]
impl PlatformTextSystem for WholeGlyphs {
    fn glyph_raster_bounds(&self, params: &RenderGlyphParams) -> Result<Bounds<DevicePixels>> {
        let bounds = self.gpui.glyph_raster_bounds(params)?;
        let Some(drawn) = self.draw(params, bounds) else { return Ok(bounds) };
        let bounds = drawn.bounds;
        *self.drawn() = Some(drawn);
        Ok(bounds)
    }

    fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        bounds: Bounds<DevicePixels>,
    ) -> Result<(Size<DevicePixels>, Vec<u8>)> {
        match self.drawn().take_if(|d| d.params == *params && d.bounds == bounds) {
            Some(drawn) => Ok((bounds.size, drawn.alpha)),
            None => self.gpui.rasterize_glyph(params, bounds),
        }
    }

    as_gpui! {
        fn add_fonts(fonts: Vec<Cow<'static, [u8]>>) -> Result<()>;
        fn set_missing_glyph_sink(sink: Option<Arc<dyn MissingGlyphSink>>);
        fn all_font_names() -> Vec<String>;
        fn font_id(descriptor: &Font) -> Result<FontId>;
        fn prewarm_fonts(font_ids: &[FontId]);
        fn font_metrics(font_id: FontId) -> FontMetrics;
        fn typographic_bounds(font_id: FontId, glyph_id: GlyphId) -> Result<Bounds<f32>>;
        fn advance(font_id: FontId, glyph_id: GlyphId) -> Result<Size<f32>>;
        fn glyph_for_char(font_id: FontId, ch: char) -> Option<GlyphId>;
        fn layout_line(text: &str, font_size: Pixels, runs: &[FontRun]) -> LineLayout;
        fn recommended_rendering_mode(font_id: FontId, font_size: Pixels) -> TextRenderingMode;
        fn glyph_dilation_for_color(color: Hsla) -> u8;
    }
}

#[warn(clippy::missing_trait_methods)]
impl Platform for Mac {
    fn text_system(&self) -> Arc<dyn PlatformTextSystem> {
        self.text.clone()
    }

    as_gpui! {
        fn platform_info() -> PlatformInfo;
        fn background_executor() -> BackgroundExecutor;
        fn foreground_executor() -> ForegroundExecutor;
        fn run(on_finish_launching: Box<dyn FnOnce()>);
        fn quit();
        fn set_initial_windowing(request: WindowingRequest);
        fn request_windowing(request: WindowingRequest) -> Task<Result<()>>;
        fn restart(binary_path: Option<PathBuf>, arguments: Vec<OsString>);
        fn activate(ignoring_other_apps: bool);
        fn set_activation_policy(policy: ActivationPolicy);
        fn hide();
        fn hide_other_apps();
        fn unhide_other_apps();
        fn displays() -> Vec<Rc<dyn PlatformDisplay>>;
        fn primary_display() -> Option<Rc<dyn PlatformDisplay>>;
        fn on_displays_changed(callback: Box<dyn FnMut()>);
        fn active_window() -> Option<AnyWindowHandle>;
        fn window_stack() -> Option<Vec<AnyWindowHandle>>;
        fn is_screen_capture_supported() -> bool;
        fn screen_capture_sources() -> oneshot::Receiver<Result<Vec<Rc<dyn ScreenCaptureSource>>>>;
        fn open_window(handle: AnyWindowHandle, options: WindowParams) -> Result<Box<dyn PlatformWindow>>;
        fn window_appearance() -> WindowAppearance;
        fn set_window_appearance(appearance: Option<WindowAppearance>);
        fn button_layout() -> Option<WindowButtonLayout>;
        fn text_scale_factor() -> f32;
        fn on_text_scale_factor_change(callback: Box<dyn FnMut()>);
        fn open_url(url: &str);
        fn on_open_urls(callback: Box<dyn FnMut(Vec<String>)>);
        fn register_url_scheme(url: &str) -> Task<Result<()>>;
        fn prompt_for_paths(options: PathPromptOptions) -> oneshot::Receiver<Result<Option<Vec<PathBuf>>>>;
        fn prompt_for_new_path(directory: &Path, suggested_name: Option<&str>) -> oneshot::Receiver<Result<Option<PathBuf>>>;
        fn can_select_mixed_files_and_dirs() -> bool;
        fn reveal_path(path: &Path);
        fn open_with_system(path: &Path);
        fn on_quit(callback: Box<dyn FnMut() -> bool>);
        fn on_reopen(callback: Box<dyn FnMut()>);
        fn on_system_sleep(callback: Box<dyn FnMut()>);
        fn on_system_wake(callback: Box<dyn FnMut()>);
        fn on_app_lifecycle(callback: Box<dyn FnMut(AppLifecyclePhase)>);
        fn on_memory_warning(callback: Box<dyn FnMut()>);
        fn gestures() -> Option<Rc<dyn PlatformGestures>>;
        fn set_menus(menus: Vec<Menu>, keymap: &Keymap);
        fn get_menus() -> Option<Vec<OwnedMenu>>;
        fn set_dock_menu(menu: Vec<MenuItem>, keymap: &Keymap);
        fn perform_dock_menu_action(action: usize);
        fn add_recent_document(path: &Path);
        fn update_jump_list(menus: Vec<MenuItem>, entries: Vec<SmallVec<[PathBuf; 2]>>) -> Task<Vec<SmallVec<[PathBuf; 2]>>>;
        fn on_app_menu_action(callback: Box<dyn FnMut(&dyn Action)>);
        fn on_will_open_app_menu(callback: Box<dyn FnMut()>);
        fn on_validate_app_menu_command(callback: Box<dyn FnMut(&dyn Action) -> bool>);
        fn debug_state() -> serde_json::Value;
        fn thermal_state() -> ThermalState;
        fn on_thermal_state_change(callback: Box<dyn FnMut()>);
        fn prevent_idle_sleep(reason: &str) -> Task<Result<ActivityGuard>>;
        fn power_mode() -> PowerMode;
        fn on_power_mode_change(callback: Box<dyn FnMut()>);
        fn set_app_identity(identifier: &str, name: &str);
        fn show_system_notification(notification: SystemNotification);
        fn dismiss_system_notification(tag: &str) -> Task<()>;
        fn on_system_notification_response(callback: Box<dyn FnMut(SystemNotificationResponse)>);
        fn compositor_name() -> &'static str;
        fn graphical_environment() -> Option<GraphicalEnvironment>;
        fn app_path() -> Result<PathBuf>;
        fn path_for_auxiliary_executable(name: &str) -> Result<PathBuf>;
        fn set_cursor_style(style: CursorStyle);
        fn hide_cursor_until_mouse_moves();
        fn is_cursor_visible() -> bool;
        fn should_auto_hide_scrollbars() -> bool;
        fn read_from_clipboard() -> Option<ClipboardItem>;
        fn write_to_clipboard(item: ClipboardItem);
        fn read_from_clipboard_async() -> Task<Result<Option<ClipboardItem>, ClipboardReadError>>;
        fn read_from_find_pasteboard() -> Option<ClipboardItem>;
        fn write_to_find_pasteboard(item: ClipboardItem);
        fn write_credentials(url: &str, username: &str, password: &[u8]) -> Task<Result<()>>;
        fn write_credentials_if_not_exists(url: &str, username: &str, password: &[u8]) -> Task<Result<bool>>;
        fn read_credentials(url: &str) -> Task<Result<Option<(String, Vec<u8>)>>>;
        fn delete_credentials(url: &str) -> Task<Result<()>>;
        fn keyboard_layout() -> Box<dyn PlatformKeyboardLayout>;
        fn keyboard_mapper() -> Rc<dyn PlatformKeyboardMapper>;
        fn on_keyboard_layout_change(callback: Box<dyn FnMut()>);
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's `test` macro would replace `#[test]`.
    use super::WholeGlyphs;
    use gpui_kit::{
        DevicePixels, Font, FontStyle, FontWeight, PlatformTextSystem, RenderGlyphParams, SUBPIXEL_VARIANTS_X, Size, font, point, px,
    };
    use std::sync::{Arc, Mutex};

    fn ink((_, alpha): &(Size<DevicePixels>, Vec<u8>)) -> u64 {
        alpha.iter().map(|&a| a as u64).sum()
    }

    #[test]
    fn large_letters_are_drawn_whole() {
        let gpui: Arc<dyn PlatformTextSystem> = Arc::new(gpui_platform_apple::AppleTextSystem::new());
        let text = WholeGlyphs { gpui: gpui.clone(), drawn: Mutex::default() };
        for family in [".SystemUIFont", "Helvetica Neue"] {
            for (weight, style) in [
                (FontWeight::NORMAL, FontStyle::Normal),
                (FontWeight::SEMIBOLD, FontStyle::Normal),
                (FontWeight::BOLD, FontStyle::Normal),
                (FontWeight::BOLD, FontStyle::Italic),
            ] {
                let font_id = text.font_id(&Font { weight, style, ..font(family) }).unwrap();
                for (size, scale_factor) in [(12., 2.), (40., 1.), (40., 2.), (65.7, 2.), (102., 2.), (173., 2.)] {
                    for (ix, letter) in "oegyviswdjGYQWf,08".chars().enumerate() {
                        let params = RenderGlyphParams {
                            font_id,
                            glyph_id: text.glyph_for_char(font_id, letter).unwrap(),
                            font_size: px(size),
                            subpixel_variant: point(ix as u8 % SUBPIXEL_VARIANTS_X, 0),
                            scale_factor,
                            is_emoji: false,
                            subpixel_rendering: false,
                            dilation: 4,
                        };
                        let bounds = text.glyph_raster_bounds(&params).unwrap();
                        let room = bounds.dilate(DevicePixels((size * scale_factor) as i32));
                        let whole = ink(&gpui.rasterize_glyph(&params, room).unwrap());
                        let what = format!("{letter} in {family} {weight:?} {style:?} at {size} x{scale_factor}");
                        let kept = text.rasterize_glyph(&params, bounds).unwrap();
                        assert_eq!(ink(&kept), whole, "{what}");
                        // GPUI asks for the picture alone when another window draws the same glyph.
                        assert_eq!(ink(&text.rasterize_glyph(&params, bounds).unwrap()), whole, "{what}, again");
                    }
                }
            }
        }
    }
}
