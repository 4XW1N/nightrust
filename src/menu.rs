//! The menu of a song: add it to the queue or to a library, start its radio mix, or go to its artist. The Windows app
//! opens it with the right mouse button, the phone with a long press; each draws it its own way.
use crate::config::Service;
use crate::music::{Item, Load, Player};

#[derive(Clone, PartialEq, Debug)]
pub enum Act {
    /// Right after the current song.
    Next,
    Queue,
    /// Out of the queue.
    Remove,
    /// Shows the libraries to choose from.
    Choose,
    /// Into this library; one without an address is Liked Songs.
    Save(Item),
    /// Plays the song and similar ones after it.
    Radio,
    Artist,
}

pub struct Menu {
    pub song: Item,
    /// Where it was asked for.
    pub x: f32,
    pub y: f32,
    pub scroll: f32,
    /// Its place, when it was asked for in the queue.
    pub queued: Option<usize>,
    choosing: bool,
}

impl Menu {
    pub fn new(song: Item, x: f32, y: f32) -> Menu {
        Menu { song, x, y, scroll: 0.0, queued: None, choosing: false }
    }
    /// The lines of the menu. Those without an action only say something.
    pub fn rows(&self, m: &Player) -> Vec<(String, Option<Act>)> {
        let liked = Act::Save(Item { title: "Liked Songs".into(), ..Item::default() });
        if !self.choosing {
            let save = match m.service {
                Service::Spotify => ("Add to Liked Songs".into(), Some(liked)),
                _ => ("Add to a library".into(), Some(Act::Choose)),
            };
            let radio = ("Start radio mix".into(), Some(Act::Radio));
            let mut rows = vec![("Play next".into(), Some(Act::Next)), ("Add to queue".into(), Some(Act::Queue)), save, radio];
            rows.push(("Go to artist".into(), Some(Act::Artist)));
            if self.queued.is_some_and(|n| n != m.at) {
                rows.push(("Remove from queue".into(), Some(Act::Remove)));
            }
            return rows;
        }
        let mut rows = vec![("Liked Songs".into(), Some(liked))];
        match m.choice.as_ref().map(|c| (&c.load, &c.lists)) {
            Some((Load::Waiting, _)) => rows.push(("Loading your libraries…".into(), None)),
            Some((Load::Failed(why), _)) => rows.push((why.clone(), None)),
            Some((Load::Done, lists)) => rows.extend(lists.iter().map(|l| (l.title.clone(), Some(Act::Save(l.clone()))))),
            None => {}
        }
        rows
    }
    /// Does what was chosen. Says whether the menu stays open.
    pub fn act(&mut self, act: Act, m: &mut Player) -> bool {
        match act {
            Act::Next => m.add_next(self.song.clone()),
            Act::Queue => m.add(self.song.clone()),
            Act::Remove => {
                // The queue may have changed under the menu.
                if let Some(n) = self.queued.filter(|n| m.queue.get(*n).is_some_and(|i| i.id == self.song.id)) {
                    m.remove(n);
                }
            }
            Act::Choose => {
                m.choose(&self.song);
                (self.choosing, self.scroll) = (true, 0.0);
                return true;
            }
            Act::Save(to) => m.save(&self.song, &to),
            Act::Radio => m.start_radio(self.song.clone()),
            Act::Artist => m.open_artist(&self.song),
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn libraries_are_offered_once_they_are_known() {
        let mut m = Player::new(1.0);
        let mut menu = Menu::new(Item { id: "a".into(), title: "A".into(), ..Item::default() }, 0.0, 0.0);
        assert_eq!(menu.rows(&m).len(), 5);
        assert!(menu.act(Act::Choose, &mut m));
        assert!(menu.rows(&m)[1].1.is_none());
        m.receive(r#"{"type":"ready","signed_in":true}"#);
        let n = m.take_messages().iter().find(|m| m["what"] == "libraries").unwrap()["n"].clone();
        m.receive(&format!(r#"{{"type":"page","n":{n},"page":{{"shelves":[{{"items":[{{"list":"PL1","title":"Night"}}]}}]}}}}"#));
        let (name, act) = menu.rows(&m)[1].clone();
        assert_eq!(name, "Night");
        assert!(!menu.act(act.unwrap(), &mut m));
        assert!(m.take_messages().iter().any(|m| m["what"] == "save" && m["arg"] == "a PL1"));
    }
    #[test]
    fn a_queued_song_can_be_taken_out() {
        let mut m = Player::new(1.0);
        let songs: Vec<Item> = ["a", "b", "c"].map(|id| Item { id: id.into(), ..Item::default() }).into();
        m.play_list(&songs, 0);
        let mut menu = Menu { queued: Some(1), ..Menu::new(songs[1].clone(), 0.0, 0.0) };
        let (name, act) = menu.rows(&m).pop().unwrap();
        assert_eq!(name, "Remove from queue");
        menu.act(act.clone().unwrap(), &mut m);
        assert_eq!(m.queue.len(), 2);
        // Another song is there by now.
        menu.act(act.unwrap(), &mut m);
        assert_eq!(m.queue.len(), 2);
        let menu = Menu { queued: Some(0), ..Menu::new(songs[0].clone(), 0.0, 0.0) };
        assert_eq!(menu.rows(&m).len(), 5, "the current song stays");
    }
    #[test]
    fn a_radio_mix_starts_from_the_menu() {
        for service in [Service::Spotify, Service::YouTubeMusic] {
            let mut m = Player::of(service, 1.0);
            let mut menu = Menu::new(Item { id: "a".into(), title: "A".into(), ..Item::default() }, 0.0, 0.0);
            let (name, act) = menu.rows(&m)[3].clone();
            assert_eq!(name, "Start radio mix");
            assert!(!menu.act(act.unwrap(), &mut m));
            assert_eq!(m.song().unwrap().id, "a");
        }
    }
    #[test]
    fn spotify_saves_to_liked_songs_directly() {
        let menu = Menu::new(Item::default(), 0.0, 0.0);
        assert!(matches!(&menu.rows(&Player::of(Service::Spotify, 1.0))[2].1, Some(Act::Save(l)) if l.list.is_empty()));
    }
}
