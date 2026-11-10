use super::common_key_events;
use crate::core::action::Action;
use crate::core::app::App;
use crate::core::input::Arrow;
use crate::tui::event::Key;

/// The Queue screen lists the played rows (Spotify's own queue only), the
/// "Now playing" header and one row per upcoming item. The selection counts
/// from the header: 0 is "Now playing" (non-actionable), `k > 0` maps to
/// `shown_queue_uris()[k - 1]` and `k < 0` to the `k`-th played row above it,
/// so it stays on the same row while the history above refreshes.
pub fn handler(key: Key, app: &mut App) {
  match key {
    k if common_key_events::down_event(k, &app.user_config.keys) => move_selection(1, app),
    k if common_key_events::up_event(k, &app.user_config.keys) => move_selection(-1, app),
    // Shift+J / Shift+K, Shift+Down / Shift+Up or Alt+Down / Alt+Up reorder
    // the selected item (hardcoded per design, not rebindable).
    Key::Char('J') | Key::AltArrow(Arrow::Down) | Key::ShiftArrow(Arrow::Down) => reorder(1, app),
    Key::Char('K') | Key::AltArrow(Arrow::Up) | Key::ShiftArrow(Arrow::Up) => reorder(-1, app),
    k if common_key_events::high_event(k) => app.view.queue_selected_index = first_row(app),
    k if common_key_events::low_event(k) => app.view.queue_selected_index = last_row(app),
    k if k == app.user_config.keys.remove_from_queue => remove_selected(app),
    Key::Char('s') => {
      app.reshuffle_queue();
      app.view.queue_selected_index = 0;
    }
    Key::Enter => play_selected(app),
    _ => {}
  }
}

fn queue_item_uri(app: &App, position: usize) -> Option<String> {
  app.shown_queue_uris().get(position).cloned().flatten()
}

/// The selected upcoming row's position, `None` on the header or a played row.
fn upcoming_position(app: &App) -> Option<usize> {
  usize::try_from(app.view.queue_selected_index - 1).ok()
}

/// Play the selected row: jump ahead to an upcoming one, or back to a played one.
fn play_selected(app: &mut App) {
  let selected = app.view.queue_selected_index;
  if selected < 0 {
    let previous = app.shown_previous_uris();
    let position = previous.len() - selected.unsigned_abs();
    if let Some(uri) = previous.get(position).cloned().flatten() {
      app.play_previous_queue_item(&uri, position);
      app.view.queue_selected_index = 0;
    }
    return;
  }
  let Some(position) = upcoming_position(app) else {
    return;
  };
  let Some(uri) = queue_item_uri(app, position) else {
    return;
  };
  app.apply(Action::PlayQueueItem { uri, position });
  app.view.queue_selected_index = 1;
}

fn first_row(app: &App) -> isize {
  -(app.shown_previous_uris().len() as isize)
}

fn last_row(app: &App) -> isize {
  app.shown_queue_uris().len() as isize
}

fn move_selection(delta: isize, app: &mut App) {
  let (first, last) = (first_row(app), last_row(app));
  // A cursor past a shrunk queue moves from the last row, not from where it was.
  let current = app.view.queue_selected_index.clamp(first, last);
  app.view.queue_selected_index = (current + delta).clamp(first, last);
}

/// Remove the selected queue item and clamp the selection to the shortened list.
/// The header and the played rows are non-actionable.
fn remove_selected(app: &mut App) {
  let Some(position) = upcoming_position(app) else {
    return;
  };
  if let Some(uri) = queue_item_uri(app, position) {
    app.apply(Action::RemoveFromQueue { uri, position });
    app.view.queue_selected_index = app.view.queue_selected_index.min(last_row(app));
  }
}

/// Swap the selected item with its neighbor and move the selection with it, so
/// the highlighted row keeps following the same item. No wrap at the ends.
fn reorder(delta: isize, app: &mut App) {
  let Some(idx) = upcoming_position(app) else {
    return;
  };
  let len = app.shown_queue_uris().len();
  let Some(uri) = queue_item_uri(app, idx) else {
    return;
  };
  match delta {
    1 if idx + 1 < len => {
      app.apply(Action::MoveQueueItem {
        uri,
        from: idx,
        to: idx + 1,
      });
      app.view.queue_selected_index += 1;
    }
    -1 if idx > 0 => {
      app.apply(Action::MoveQueueItem {
        uri,
        from: idx,
        to: idx - 1,
      });
      app.view.queue_selected_index -= 1;
    }
    _ => {}
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::core::plugin_api::{PlayableInfo, TrackInfo};
  use crate::core::user_config::UserConfig;
  use std::sync::mpsc::channel;
  use std::time::SystemTime;

  fn track(uri: &str, name: &str) -> TrackInfo {
    TrackInfo {
      generated_name: None,
      uri: Some(uri.to_string()),
      name: name.to_string(),
      artists: vec!["Artist".to_string()],
      album: "Album".to_string(),
      duration_ms: 1000,
      id: None,
      album_id: None,
      artist_refs: vec![],
      is_playable: true,
      is_local: false,
      track_number: 0,
      explicit: false,
      image_url: None,
      release_date: None,
    }
  }

  fn app_with_queue(names: &[&str]) -> App {
    let (tx, _rx) = channel();
    let mut app = App::new(tx, UserConfig::new(), Some(SystemTime::now()));
    for name in names {
      app.add_track_to_native_queue(track("spotify:track:x", name));
    }
    app
  }

  #[test]
  fn j_moves_onto_the_spotify_queue_rows_of_an_external_device() {
    let mut app = app_with_queue(&[]);
    crate::core::test_helpers::play_elsewhere_with_queue(
      &mut app,
      vec![
        PlayableInfo::Track(track("spotify:track:a", "A")),
        PlayableInfo::Track(track("spotify:track:b", "B")),
      ],
    );
    for _ in 0..3 {
      handler(Key::Char('j'), &mut app);
    }
    assert_eq!(app.view.queue_selected_index, 2);
  }

  #[test]
  fn k_from_a_cursor_past_a_shrunk_queue_moves_up_from_the_last_row() {
    let mut app = app_with_queue(&["A", "B"]);
    app.view.queue_selected_index = 20;
    handler(Key::Char('k'), &mut app);
    assert_eq!(app.view.queue_selected_index, 1);
  }

  #[test]
  fn spotifys_played_rows_are_selectable_above_now_playing() {
    let (mut app, rx) = crate::core::test_helpers::app_showing_spotify_queue(
      &["0000000000000000000003"],
      &["0000000000000000000001", "0000000000000000000002"],
    );

    for _ in 0..3 {
      handler(Key::Up, &mut app);
    }
    assert_eq!(
      app.view.queue_selected_index, -2,
      "stops at the oldest played row"
    );
    handler(Key::Char('L'), &mut app);
    assert_eq!(app.view.queue_selected_index, 1);
    handler(Key::Char('H'), &mut app);
    assert_eq!(app.view.queue_selected_index, -2);

    // Remove and reorder leave a played row alone; Enter plays it again.
    handler(app.user_config.keys.remove_from_queue, &mut app);
    handler(Key::Char('J'), &mut app);
    assert!(rx.try_recv().is_err());
    handler(Key::Enter, &mut app);
    assert!(rx.try_recv().is_ok());
    assert_eq!(app.view.queue_selected_index, 0);
  }

  #[test]
  fn l_selects_the_last_queue_row() {
    let mut app = app_with_queue(&["A", "B", "C"]);
    handler(Key::Char('L'), &mut app);
    assert_eq!(app.view.queue_selected_index, 3);
  }

  #[test]
  fn h_selects_the_now_playing_row() {
    let mut app = app_with_queue(&["A", "B", "C"]);
    app.view.queue_selected_index = 3;
    handler(Key::Char('H'), &mut app);
    assert_eq!(app.view.queue_selected_index, 0);
  }

  #[test]
  fn move_selection_clamps_to_rows() {
    let mut app = app_with_queue(&["A", "B"]);
    // Rows: [now playing, A, B] => max index 2.
    app.view.queue_selected_index = 0;
    move_selection(-1, &mut app);
    assert_eq!(app.view.queue_selected_index, 0);
    move_selection(1, &mut app);
    move_selection(1, &mut app);
    move_selection(1, &mut app);
    move_selection(1, &mut app);
    assert_eq!(app.view.queue_selected_index, 2);
  }

  #[test]
  fn remove_ignores_now_playing_row() {
    let mut app = app_with_queue(&["A", "B"]);
    app.view.queue_selected_index = 0;
    remove_selected(&mut app);
    assert_eq!(app.native_queue.len(), 2);
  }

  #[test]
  fn remove_deletes_selected_and_clamps() {
    let mut app = app_with_queue(&["A", "B"]);
    // Select last item (row 2 => native_queue[1] == "B").
    app.view.queue_selected_index = 2;
    remove_selected(&mut app);
    assert_eq!(app.native_queue.len(), 1);
    assert_eq!(app.native_queue[0].name, "A");
    // Selection clamped from 2 to the new max (row 1).
    assert_eq!(app.view.queue_selected_index, 1);
  }

  #[test]
  fn reorder_down_swaps_and_follows_item() {
    let mut app = app_with_queue(&["A", "B", "C"]);
    // Select A (row 1).
    app.view.queue_selected_index = 1;
    reorder(1, &mut app);
    assert_eq!(
      app
        .native_queue
        .iter()
        .map(|t| t.name.as_str())
        .collect::<Vec<_>>(),
      vec!["B", "A", "C"]
    );
    // Selection followed A down to row 2.
    assert_eq!(app.view.queue_selected_index, 2);
  }

  #[test]
  fn reorder_up_swaps_and_follows_item() {
    let mut app = app_with_queue(&["A", "B", "C"]);
    // Select C (row 3).
    app.view.queue_selected_index = 3;
    reorder(-1, &mut app);
    assert_eq!(
      app
        .native_queue
        .iter()
        .map(|t| t.name.as_str())
        .collect::<Vec<_>>(),
      vec!["A", "C", "B"]
    );
    assert_eq!(app.view.queue_selected_index, 2);
  }

  #[test]
  fn reorder_at_bounds_is_noop() {
    let mut app = app_with_queue(&["A", "B"]);
    // First item can't move up.
    app.view.queue_selected_index = 1;
    reorder(-1, &mut app);
    assert_eq!(app.native_queue[0].name, "A");
    assert_eq!(app.view.queue_selected_index, 1);
    // Last item can't move down.
    app.view.queue_selected_index = 2;
    reorder(1, &mut app);
    assert_eq!(app.native_queue[1].name, "B");
    assert_eq!(app.view.queue_selected_index, 2);
    // Now-playing row is non-actionable.
    app.view.queue_selected_index = 0;
    reorder(1, &mut app);
    assert_eq!(app.view.queue_selected_index, 0);
  }

  #[test]
  fn enter_drops_the_rows_above_the_selection_and_selects_the_new_head() {
    let mut app = app_with_queue(&["A", "B", "C"]);
    // Select C (row 3): A and B are dropped, C becomes the head.
    app.view.queue_selected_index = 3;
    handler(Key::Enter, &mut app);
    assert_eq!(
      app
        .native_queue
        .iter()
        .map(|t| t.name.as_str())
        .collect::<Vec<_>>(),
      vec!["C"]
    );
    assert_eq!(app.view.queue_selected_index, 1);
  }

  #[test]
  fn enter_on_the_now_playing_row_changes_nothing() {
    let mut app = app_with_queue(&["A", "B"]);
    app.view.queue_selected_index = 0;
    handler(Key::Enter, &mut app);
    assert_eq!(app.native_queue.len(), 2);
    assert_eq!(app.view.queue_selected_index, 0);
  }
}
