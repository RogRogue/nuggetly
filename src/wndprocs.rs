use super::*;

fn mouse_xy_dip(lparam: LPARAM, scale: f32) -> (f32, f32) {
    let x = (lparam.0 & 0xFFFF) as i16 as f32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
    (x / scale, y / scale)
}

unsafe fn cursor_inside_hwnd(hwnd: HWND) -> bool {
    let mut pt = POINT::default();
    let mut rc = RECT::default();
    if GetCursorPos(&mut pt).is_ok() && GetWindowRect(hwnd, &mut rc).is_ok() {
        pt.x >= rc.left && pt.x < rc.right && pt.y >= rc.top && pt.y < rc.bottom
    } else {
        false
    }
}

pub(crate) unsafe extern "system" fn widget_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // FluentFlyout Explorer freeze protection messages
    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_GETOBJECT | WM_SHOWWINDOW | WM_WINDOWPOSCHANGING | WM_NCCALCSIZE | WM_IME_SETCONTEXT
        | WM_IME_NOTIFY => return LRESULT(0),
        _ => {}
    }

    // Open the modal context menu outside APP's RefCell borrow so re-entrant
    // WM_MOUSELEAVE and timer messages are processed instead of dropped.
    if msg == WM_RBUTTONUP {
        let (status, has_active_track) = APP.with(|cell| {
            cell.try_borrow()
                .ok()
                .and_then(|b| {
                    b.as_ref()
                        .map(|a| (a.update_status.clone(), a.track.is_active))
                })
                .unwrap_or((UpdateStatus::Idle, false))
        });
        let cmd = show_context_menu(hwnd, &status, has_active_track);
        APP.with(|cell| {
            if let Ok(mut borrow) = cell.try_borrow_mut() {
                if let Some(app) = borrow.as_mut() {
                    let mut changed = false;
                    if let Some(idx) = app.widget_index(hwnd) {
                        app.widgets[idx].tracking_mouse = false;
                        if !cursor_inside_hwnd(hwnd) {
                            changed = app.widgets[idx].set_hovered(false);
                        }
                    }
                    if changed {
                        app.refresh_widget_widths();
                        app.render_all();
                    }
                    app.handle_context_cmd(cmd);
                }
            }
        });
        return LRESULT(0);
    }

    let handled = APP.with(|cell| {
        let Ok(mut borrow) = cell.try_borrow_mut() else {
            return None;
        };
        let Some(app) = borrow.as_mut() else {
            return None;
        };
        let Some(idx) = app.widget_index(hwnd) else {
            return None;
        };
        if app.widgets[idx].hidden_for_fullscreen {
            return Some(LRESULT(0));
        }

        match msg {
            WM_MBUTTONUP => {
                if app.preview_mode {
                    app.track.is_playing = !app.track.is_playing;
                    app.update_visualizer_state();
                } else if let Some(ref s) = app.smtc {
                    s.send(SmtcCommand::TogglePlayPause);
                }
                app.render_all();
                Some(LRESULT(0))
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) as i16) as i32;
                let step = if delta > 0 { 5 } else { -5 };
                if let Some(pct) = audio::adjust_app_volume(&app.track.source_app_token, step) {
                    app.widgets[idx].volume_hud = Some((pct, Instant::now()));
                    app.flyout.volume_percent = pct.min(100);
                    if step > 0 {
                        app.flyout.volume_muted = false;
                    }
                    app.render_all();
                }
                Some(LRESULT(0))
            }
            WM_DPICHANGED | WM_DPICHANGED_AFTERPARENT => {
                let cover = app.track.thumbnail_bytes.clone();
                let cover_bytes = cover.as_ref().map(|a| a.as_slice());
                app.widgets[idx].force_refresh(&app.ctx, cover_bytes);
                app.widgets[idx].sync_parent_and_position(
                    &app.ctx,
                    app.track.is_active,
                    cover_bytes,
                );
                app.render_all();
                Some(LRESULT(0))
            }
            WM_MOUSEMOVE => {
                if !app.widgets[idx].tracking_mouse {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                    app.widgets[idx].tracking_mouse = true;
                }
                let (x, y) = mouse_xy_dip(lparam, app.widgets[idx].scale);
                let c1 = app.widgets[idx].set_hovered(true);
                if c1 {
                    app.refresh_widget_widths();
                }
                let effective_controls = app.widgets[idx]
                    .effective_show_controls(app.controls_enabled, app.show_visualizer);
                let c2 = app.widgets[idx].update_button_hover(x, y, effective_controls);
                if c1 || c2 {
                    app.render_all();
                }
                Some(LRESULT(0))
            }
            WM_MOUSELEAVE => {
                app.widgets[idx].tracking_mouse = false;
                if app.widgets[idx].set_hovered(false) {
                    app.refresh_widget_widths();
                    app.render_all();
                }
                Some(LRESULT(0))
            }
            WM_LBUTTONDOWN => {
                let (x, y) = mouse_xy_dip(lparam, app.widgets[idx].scale);
                let effective_controls = app.widgets[idx]
                    .effective_show_controls(app.controls_enabled, app.show_visualizer);
                if effective_controls {
                    let m = app.widgets[idx].metrics();
                    let prev_r = m.prev_rect();
                    let play_r = m.play_rect();
                    let next_r = m.next_rect();
                    app.widgets[idx].press_prev = point_in_rect(x, y, prev_r);
                    app.widgets[idx].press_play = point_in_rect(x, y, play_r);
                    app.widgets[idx].press_next = point_in_rect(x, y, next_r);
                    app.widgets[idx].press_body = !app.widgets[idx].press_prev
                        && !app.widgets[idx].press_play
                        && !app.widgets[idx].press_next;
                } else {
                    app.widgets[idx].press_prev = false;
                    app.widgets[idx].press_play = false;
                    app.widgets[idx].press_next = false;
                    app.widgets[idx].press_body = true;
                }
                app.render_all();
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                let (x, y) = mouse_xy_dip(lparam, app.widgets[idx].scale);
                let m = app.widgets[idx].metrics();
                let prev_r = m.prev_rect();
                let play_r = m.play_rect();
                let next_r = m.next_rect();
                let effective_controls = app.widgets[idx]
                    .effective_show_controls(app.controls_enabled, app.show_visualizer);
                let was_prev = app.widgets[idx].press_prev;
                let was_play = app.widgets[idx].press_play;
                let was_next = app.widgets[idx].press_next;
                let was_body = app.widgets[idx].press_body;
                app.widgets[idx].press_prev = false;
                app.widgets[idx].press_play = false;
                app.widgets[idx].press_next = false;
                app.widgets[idx].press_body = false;

                if was_prev && effective_controls && point_in_rect(x, y, prev_r) {
                    if let Some(ref s) = app.smtc {
                        s.send(SmtcCommand::SkipPrevious);
                    }
                } else if was_play && effective_controls && point_in_rect(x, y, play_r) {
                    if app.preview_mode {
                        app.track.is_playing = !app.track.is_playing;
                        app.update_visualizer_state();
                    } else if let Some(ref s) = app.smtc {
                        s.send(SmtcCommand::TogglePlayPause);
                    }
                } else if was_next && effective_controls && point_in_rect(x, y, next_r) {
                    if let Some(ref s) = app.smtc {
                        s.send(SmtcCommand::SkipNext);
                    }
                } else if was_body
                    && (!effective_controls
                        || (!point_in_rect(x, y, prev_r)
                            && !point_in_rect(x, y, play_r)
                            && !point_in_rect(x, y, next_r)))
                {
                    app.toggle_flyout(idx);
                }
                app.render_all();
                Some(LRESULT(0))
            }
            _ => None,
        }
    });

    handled.unwrap_or_else(|| default_wndproc(hwnd, msg, wparam, lparam))
}

pub(crate) unsafe extern "system" fn host_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let handled = APP.with(|cell| {
        let Ok(mut borrow) = cell.try_borrow_mut() else {
            return None;
        };
        let Some(app) = borrow.as_mut() else {
            return None;
        };

        if app.host.taskbar_created_msg != 0 && msg == app.host.taskbar_created_msg {
            let cover = app.track.thumbnail_bytes.clone();
            let cover_bytes = cover.as_ref().map(|a| a.as_slice());
            for widget in app.widgets.iter_mut() {
                widget.force_refresh(&app.ctx, cover_bytes);
            }
            app.refresh_taskbars();
            return Some(LRESULT(0));
        }

        match msg {
            WM_APP_TRACK_UPDATED
            | WM_APP_TIMELINE_UPDATED
            | WM_APP_LYRICS_UPDATED
            | WM_APP_UPDATE_CHANGED
            | WM_APP_VISUALIZER_UPDATED => {
                app.drain_events();
                Some(LRESULT(0))
            }
            WM_SETTINGCHANGE => {
                app.is_light_theme = settings::is_system_light_theme();
                app.flyout.set_light_theme(app.is_light_theme);
                app.settings_win.set_light_theme(app.is_light_theme);
                app.high_contrast = read_system_high_contrast();
                app.recompute_accent();
                if app.refresh_taskbar_mode() {
                    app.apply_layout_mode(false);
                }
                app.sync_widget_layout();
                app.push_settings_state();
                app.render_all();
                Some(LRESULT(0))
            }
            WM_DISPLAYCHANGE => {
                app.refresh_taskbars();
                app.update_fullscreen_hiding();
                app.push_settings_state_if_status_changed();
                Some(LRESULT(0))
            }
            WM_TIMER => {
                match wparam.0 {
                    TIMER_ANIM => {
                        app.render_inner(false);
                    }
                    TIMER_LYRICS => {
                        if app.update_active_lyric(true) {
                            app.render_all();
                        }
                    }
                    TIMER_ANCHOR => {
                        app.refresh_taskbars();
                        app.update_fullscreen_hiding();
                        app.push_settings_state_if_status_changed();
                        let mut hover_changed = false;
                        for widget in app.widgets.iter_mut() {
                            if widget.hidden_for_fullscreen {
                                continue;
                            }
                            if widget.is_hovered && !cursor_inside_hwnd(widget.hwnd) {
                                widget.tracking_mouse = false;
                                hover_changed |= widget.set_hovered(false);
                            }
                        }
                        if hover_changed {
                            app.refresh_widget_widths();
                            app.render_all();
                        }
                    }
                    TIMER_UPDATE_CHECK => {
                        if !app.preview_mode
                            && updater::should_auto_check(
                                app.last_update_check,
                                updater::now_unix_secs(),
                            )
                        {
                            if let Some(ref u) = app.updater {
                                if !u.is_busy() {
                                    u.check(false);
                                }
                            }
                        }
                    }
                    _ => {}
                }
                Some(LRESULT(0))
            }
            _ => None,
        }
    });

    handled.unwrap_or_else(|| default_wndproc(hwnd, msg, wparam, lparam))
}

pub(crate) unsafe extern "system" fn flyout_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let handled = APP.with(|cell| {
        let Ok(mut borrow) = cell.try_borrow_mut() else {
            return None;
        };
        let Some(app) = borrow.as_mut() else {
            return None;
        };

        match msg {
            WM_ACTIVATE => {
                if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
                    app.flyout.cancel_drag();
                    if !app.flyout.keep_open_preview {
                        app.flyout.last_deactivated = Some(Instant::now());
                        app.flyout_tracking_mouse = false;
                        app.flyout.hide();
                        app.set_progress_timer(false);
                    }
                }
                Some(LRESULT(0))
            }
            WM_CAPTURECHANGED => {
                if app.flyout.drag.take().is_some() {
                    app.flyout.press_prev = false;
                    app.flyout.press_play = false;
                    app.flyout.press_next = false;
                    app.flyout.press_shuffle = false;
                    app.flyout.press_repeat = false;
                    app.flyout.press_mute = false;
                    app.flyout.press_copy = false;
                    app.flyout.press_lyric = None;
                    app.render_all();
                }
                Some(LRESULT(0))
            }
            WM_KEYDOWN => {
                if wparam.0 as u16 == VK_ESCAPE.0 {
                    app.flyout.hide();
                    app.set_progress_timer(false);
                    return Some(LRESULT(0));
                }
                None
            }
            WM_TIMER => {
                if wparam.0 == TIMER_PROGRESS {
                    app.render_all();
                }
                Some(LRESULT(0))
            }
            WM_MOUSEMOVE => {
                if !app.flyout_tracking_mouse {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                    app.flyout_tracking_mouse = true;
                }
                let (x, y) = mouse_xy_dip(lparam, app.flyout.scale);
                let targets = app.current_flyout_lyric_targets();
                let hover_changed = app.flyout.update_hover(
                    x,
                    y,
                    &targets,
                    app.track.shuffle_enabled,
                    app.track.repeat_enabled,
                );
                let drag_changed = match app.flyout.drag {
                    Some(FlyoutDrag::Progress(_)) => {
                        let ratio = FlyoutWindow::progress_ratio_at(x);
                        app.flyout.drag = Some(FlyoutDrag::Progress(ratio));
                        true
                    }
                    Some(FlyoutDrag::Volume(_)) => {
                        let ratio = FlyoutWindow::volume_ratio_at(x);
                        app.flyout.drag = Some(FlyoutDrag::Volume(ratio));
                        let pct = (ratio * 100.0).round() as u32;
                        if pct != app.flyout.volume_percent {
                            app.set_flyout_volume(pct);
                        }
                        true
                    }
                    None => false,
                };
                if hover_changed || drag_changed {
                    app.render_all();
                }
                Some(LRESULT(0))
            }
            WM_SETCURSOR => {
                if (lparam.0 & 0xFFFF) as u32 == HTCLIENT {
                    let cursor_id = if app.flyout.is_cursor_interactive() {
                        IDC_HAND
                    } else {
                        IDC_ARROW
                    };
                    if let Ok(hcur) = LoadCursorW(None, cursor_id) {
                        let _ = SetCursor(hcur);
                    }
                    return Some(LRESULT(1));
                }
                None
            }
            WM_MOUSELEAVE => {
                app.flyout_tracking_mouse = false;
                if app.flyout.clear_hover() {
                    app.render_all();
                }
                Some(LRESULT(0))
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) as i16) as i32;
                let step = if delta > 0 { 5 } else { -5 };
                let next_pct = if app.preview_mode {
                    let cur = app.flyout.volume_percent as i32;
                    let next = (cur + step).clamp(0, 100) as u32;
                    app.set_flyout_volume(next);
                    Some(next)
                } else {
                    audio::adjust_app_volume(&app.track.source_app_token, step)
                };
                if let Some(pct) = next_pct {
                    let now = Instant::now();
                    for widget in app.widgets.iter_mut() {
                        widget.volume_hud = Some((pct, now));
                    }
                    app.flyout.volume_percent = pct.min(100);
                    if step > 0 {
                        app.flyout.volume_muted = false;
                    }
                    app.flyout.pulse_volume_pill();
                    app.render_all();
                }
                Some(LRESULT(0))
            }
            WM_LBUTTONDOWN => {
                let (x, y) = mouse_xy_dip(lparam, app.flyout.scale);
                app.flyout.press_prev = false;
                app.flyout.press_play = false;
                app.flyout.press_next = false;
                app.flyout.press_shuffle = false;
                app.flyout.press_repeat = false;
                app.flyout.press_lyric = None;
                app.flyout.press_mute = FlyoutWindow::hit_mute(x, y);
                app.flyout.press_copy = FlyoutWindow::hit_copy(x, y);

                let vol_open = app.flyout.is_volume_pill_interactive();
                if let Some(ratio) = FlyoutWindow::hit_progress(x, y) {
                    app.flyout.start_drag(FlyoutDrag::Progress(ratio));
                } else if vol_open && FlyoutWindow::hit_volume(x, y).is_some() {
                    let ratio = FlyoutWindow::volume_ratio_at(x);
                    app.flyout.start_drag(FlyoutDrag::Volume(ratio));
                    let pct = (ratio * 100.0).round() as u32;
                    app.set_flyout_volume(pct);
                } else {
                    app.flyout.press_shuffle = app.track.shuffle_enabled
                        && point_in_rect(
                            x,
                            y,
                            renderer::flyout_shuffle_rect(FLYOUT_WIDTH_DIP),
                        );
                    app.flyout.press_prev =
                        point_in_rect(x, y, renderer::flyout_prev_rect(FLYOUT_WIDTH_DIP));
                    app.flyout.press_play =
                        point_in_rect(x, y, renderer::flyout_play_rect(FLYOUT_WIDTH_DIP));
                    app.flyout.press_next = !vol_open
                        && point_in_rect(x, y, renderer::flyout_next_rect(FLYOUT_WIDTH_DIP));
                    app.flyout.press_repeat = !vol_open
                        && app.track.repeat_enabled
                        && point_in_rect(x, y, renderer::flyout_repeat_rect(FLYOUT_WIDTH_DIP));
                    let targets = app.current_flyout_lyric_targets();
                    app.flyout.press_lyric = app
                        .flyout
                        .hit_lyric_slot(x, y, &targets)
                        .and_then(|slot| targets[slot].map(|ms| (slot, ms)));
                }
                app.render_all();
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                let (x, y) = mouse_xy_dip(lparam, app.flyout.scale);

                if let Some(drag) = app.flyout.drag.take() {
                    app.flyout.cancel_drag();
                    match drag {
                        FlyoutDrag::Progress(_) => {
                            let ratio = FlyoutWindow::progress_ratio_at(x);
                            if app.track.duration_ms > 0 {
                                let target_ms =
                                    (app.track.duration_ms as f64 * ratio as f64).round() as i64;
                                app.seek_to_ms(target_ms);
                            }
                        }
                        FlyoutDrag::Volume(_) => {
                            let ratio = FlyoutWindow::volume_ratio_at(x);
                            let pct = (ratio * 100.0).round() as u32;
                            app.set_flyout_volume(pct);
                        }
                    }
                    app.render_all();
                    return Some(LRESULT(0));
                }

                let ws = app.flyout.press_shuffle;
                let wp = app.flyout.press_prev;
                let wpl = app.flyout.press_play;
                let wn = app.flyout.press_next;
                let wr = app.flyout.press_repeat;
                let wmute = app.flyout.press_mute;
                let wcopy = app.flyout.press_copy;
                let wlyric = app.flyout.press_lyric.take();
                app.flyout.press_prev = false;
                app.flyout.press_play = false;
                app.flyout.press_next = false;
                app.flyout.press_shuffle = false;
                app.flyout.press_repeat = false;
                app.flyout.press_mute = false;
                app.flyout.press_copy = false;

                if ws
                    && app.track.shuffle_enabled
                    && point_in_rect(x, y, renderer::flyout_shuffle_rect(FLYOUT_WIDTH_DIP))
                {
                    if app.preview_mode {
                        app.track.shuffle_active = !app.track.shuffle_active;
                    } else if let Some(ref s) = app.smtc {
                        s.send(SmtcCommand::ToggleShuffle);
                    }
                } else if wp && point_in_rect(x, y, renderer::flyout_prev_rect(FLYOUT_WIDTH_DIP)) {
                    if let Some(ref s) = app.smtc {
                        s.send(SmtcCommand::SkipPrevious);
                    }
                } else if wpl && point_in_rect(x, y, renderer::flyout_play_rect(FLYOUT_WIDTH_DIP)) {
                    if app.preview_mode {
                        app.track.is_playing = !app.track.is_playing;
                    } else if let Some(ref s) = app.smtc {
                        s.send(SmtcCommand::TogglePlayPause);
                    }
                } else if wn && point_in_rect(x, y, renderer::flyout_next_rect(FLYOUT_WIDTH_DIP)) {
                    if let Some(ref s) = app.smtc {
                        s.send(SmtcCommand::SkipNext);
                    }
                } else if wr
                    && app.track.repeat_enabled
                    && point_in_rect(x, y, renderer::flyout_repeat_rect(FLYOUT_WIDTH_DIP))
                {
                    if app.preview_mode {
                        app.track.repeat_mode = app.track.repeat_mode.next();
                    } else if let Some(ref s) = app.smtc {
                        s.send(SmtcCommand::CycleRepeat);
                    }
                } else if wmute && FlyoutWindow::hit_mute(x, y) {
                    app.toggle_flyout_mute();
                } else if wcopy && FlyoutWindow::hit_copy(x, y) {
                    app.copy_current_track();
                } else if FlyoutWindow::hit_cover(x, y) {
                    app.flyout.hide();
                    app.set_progress_timer(false);
                    if let Some(ref s) = app.smtc {
                        s.send(SmtcCommand::FocusActiveApp);
                    }
                } else if let Some((slot, target_ms)) = wlyric {
                    if point_in_rect(
                        x,
                        y,
                        renderer::flyout_lyric_row_rect(FLYOUT_WIDTH_DIP, slot),
                    ) {
                        app.seek_to_ms(target_ms);
                    }
                }
                app.render_all();
                Some(LRESULT(0))
            }
            _ => None,
        }
    });

    handled.unwrap_or_else(|| default_wndproc(hwnd, msg, wparam, lparam))
}

pub(crate) unsafe extern "system" fn tray_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // Open the modal context menu outside APP's RefCell borrow so re-entrant
    // messages (timers, updates, WM_NULL) are processed cleanly.
    if msg == WM_TRAY_ICON && TrayIcon::is_context_click(lparam) {
        let (status, has_active_track) = APP.with(|cell| {
            cell.try_borrow()
                .ok()
                .and_then(|b| {
                    b.as_ref()
                        .map(|a| (a.update_status.clone(), a.track.is_active))
                })
                .unwrap_or((UpdateStatus::Idle, false))
        });
        let cmd = show_context_menu(hwnd, &status, has_active_track);
        APP.with(|cell| {
            if let Ok(mut borrow) = cell.try_borrow_mut() {
                if let Some(app) = borrow.as_mut() {
                    app.handle_context_cmd(cmd);
                }
            }
        });
        return LRESULT(0);
    }

    let handled = APP.with(|cell| {
        let Ok(mut borrow) = cell.try_borrow_mut() else {
            return None;
        };
        let Some(app) = borrow.as_mut() else {
            return None;
        };

        if msg == WM_TRAY_ICON {
            if TrayIcon::is_left_click(lparam) {
                app.prepare_open_settings_window();
            }
            return Some(LRESULT(0));
        } else if let Some(ref t) = app.tray {
            if t.taskbar_created_msg != 0 && msg == t.taskbar_created_msg {
                t.re_add();
                return Some(LRESULT(0));
            }
        }
        None
    });

    handled.unwrap_or_else(|| default_wndproc(hwnd, msg, wparam, lparam))
}

pub(crate) unsafe extern "system" fn settings_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_APP_SHOW_SETTINGS => {
            APP.with(|cell| {
                if let Ok(mut b) = cell.try_borrow_mut() {
                    if let Some(a) = b.as_mut() {
                        a.prepare_open_settings_window();
                    }
                }
            });
            return LRESULT(0);
        }
        WM_APP_SETTINGS_IPC => {
            let events = APP.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut b| b.as_mut().map(|a| a.settings_win.drain_events()))
                    .unwrap_or_default()
            });
            for ev in events {
                match ev {
                    SettingsProcessEvent::Exited => {
                        log::info!(target: "settings", "settings UI process exited");
                        APP.with(|cell| {
                            if let Ok(mut b) = cell.try_borrow_mut() {
                                if let Some(app) = b.as_mut() {
                                    app.settings_win.mark_exited();
                                }
                            }
                        });
                    }
                    SettingsProcessEvent::Action(raw) => {
                        let Some(action) = parse_settings_action(&raw) else {
                            log::warn!(target: "settings", "ignoring unknown settings action: {raw}");
                            continue;
                        };
                        APP.with(|cell| {
                            if let Ok(mut b) = cell.try_borrow_mut() {
                                if let Some(app) = b.as_mut() {
                                    app.handle_settings_action(action);
                                }
                            }
                        });
                    }
                }
            }
            return LRESULT(0);
        }
        _ => {}
    }

    default_wndproc(hwnd, msg, wparam, lparam)
}
