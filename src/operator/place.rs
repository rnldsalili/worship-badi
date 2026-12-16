//! Where the operator is: loading an item, and the way back to the one on air.
use super::*;

/// What fills the slide pane: one of a song, a chapter, or a service or media item.
#[derive(Default)]
pub(super) struct Loaded {
    pub song: Option<Song>,
    /// `Operator.song_item`.
    pub song_item: Option<Item>,
    pub chapter: Option<scripture::Chapter>,
    pub custom: Option<Item>,
}

/// The places the operator can come back to, all in memory. Its default is a fresh start.
#[derive(Default)]
pub(super) struct Places {
    /// What is on air while another item, not shown yet, is loaded. None once a slide of the loaded one shows.
    pub on_air: Option<OnAir>,
}

/// The item on air behind the loaded one. Which service item it is, is `Operator.live_item`.
pub(super) struct OnAir {
    pub item: Loaded,
    /// Its slides as they were, and the one on screen.
    slides: Vec<SlideItem>,
    ix: usize,
    /// `Operator.service_resume` and `loaded_at` while it was loaded.
    pub resume: Option<i64>,
    loaded_at: Option<(i64, Instant, f64)>,
}

impl Operator {
    /// Puts `item` in the slide pane, from its top, with nothing live or cued: every load comes here. Never changes the
    /// output; the item on air is kept for Previous. Whoever loads a service item marks it loaded afterwards.
    pub(super) fn load(&mut self, item: Loaded, cx: &mut Context<Self>) {
        let was = Loaded {
            song: std::mem::replace(&mut self.song, item.song),
            song_item: std::mem::replace(&mut self.song_item, item.song_item),
            chapter: std::mem::replace(&mut self.chapter, item.chapter),
            custom: std::mem::replace(&mut self.custom, item.custom),
        };
        let slides = std::mem::take(&mut self.slides);
        // Nothing shown since the load before this one: that item isn't on air, the one kept then still is.
        if let Some(ix) = self.live_ix {
            let (resume, loaded_at) = (self.service_resume, self.loaded_at);
            self.places.on_air = Some(OnAir { item: was, slides, ix, resume, loaded_at });
        }
        self.reset_position();
        self.build_slides(cx);
        cx.notify();
    }

    /// The loaded item is gone from the library: nothing is loaded, and Previous has no way back to it.
    pub(super) fn unload(&mut self, cx: &mut Context<Self>) {
        self.live_ix = None;
        self.load(Loaded::default(), cx);
        self.item_title = "".into();
        self.item_subtitle = "".into();
    }

    /// Previous before the loaded item has shown anything: loads the item on air again, at its slide, as both are now.
    /// The output isn't touched, so a video plays on and nothing fades. Does nothing when no item is on air.
    pub(super) fn back_on_air(&mut self, cx: &mut Context<Self>) {
        let Some(OnAir { mut item, slides, ix, resume, loaded_at }) = self.places.on_air.take() else { return };
        // Edited since: the song, or the service item's own choices.
        if let Some(song) = &mut item.song
            && let Some(saved) = self.full_song(song.id)
        {
            *song = saved;
        }
        let entry = self.service.iter().find(|e| Some(e.id) == self.live_item);
        match entry.map(|e| &e.item) {
            Some(it @ Item::Song { .. }) if item.song.is_some() => item.song_item = Some(it.clone()),
            Some(it) if item.custom.is_some() => item.custom = Some(it.clone()),
            _ => {}
        }
        // Another service is open since: there it is no item.
        let listed = entry.is_some();
        let loaded_item = self.live_item.filter(|&id| listed || id == service::REMOVED);
        self.reset_position();
        Loaded { song: self.song, song_item: self.song_item, chapter: self.chapter, custom: self.custom } = item;
        (self.loaded_item, self.service_resume, self.loaded_at) = (loaded_item, resume, loaded_at);
        if listed {
            self.service_sel = loaded_item;
        }
        // A countdown taken out of the service since runs on only on the output.
        self.countdown_end = self.live.read(cx).countdown.filter(|_| loaded_item == Some(service::REMOVED));
        self.slides = slides;
        self.live_ix = Some(self.slideshow_at().unwrap_or(ix));
        self.build_slides(cx);
        self.scroll_target = self.live_ix;
        cx.notify();
    }
}
