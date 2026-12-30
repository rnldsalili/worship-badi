//! Presentations on their way into Media, one at a time: PowerPoint or LibreOffice makes a PDF of each (`crate::deck`).
use super::songs::{LIST_PAD, ROW_PAD};
use super::*;
use crate::db::Media;
use crate::deck::{self, Problem};
use crate::media::MediaKind;
use crate::platform::PowerPointTrouble;
use anyhow::anyhow;
use futures::StreamExt as _;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui_kit::component::dialog::DialogId;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

/// How long quitting waits for the program to be stopped and its files to go.
const LEAVE_WITHIN: Duration = Duration::from_secs(2);

#[derive(Clone)]
struct Job {
    src: PathBuf,
    /// The media file it takes the place of, and its name then.
    into: Option<(i64, String)>,
    told: bool,
}

struct Now {
    job: Job,
    stop: Arc<AtomicBool>,
    made: Arc<Mutex<Made>>,
    /// Never sent on: it closes with the thread.
    ended: mpsc::Receiver<()>,
}

#[derive(Default)]
struct Made {
    /// The new file in the media folder, which the library doesn't know yet.
    file: Option<PathBuf>,
    media: Option<Result<Media, Problem>>,
}

struct Added {
    name: String,
    slides: u32,
    told: bool,
}

#[derive(Default)]
pub(super) struct Decks {
    now: Option<Now>,
    waiting: VecDeque<Job>,
    added: Vec<Added>,
    no_program: Option<(DialogId, Entity<NoProgram>)>,
}

/// What the dialog about it shows.
struct NoProgram {
    jobs: Vec<Job>,
    looking: bool,
    still: bool,
}

impl Decks {
    pub(super) fn adding(&self) -> bool {
        self.now.is_some()
    }
}

impl Job {
    fn file(&self) -> String {
        commands::file_name(&self.src)
    }

    fn doing(&self) -> SharedString {
        match &self.into {
            Some((_, name)) => t!("Replacing \"%{name}\"…", name = name).into(),
            None => t!("Adding \"%{name}\"…", name = self.file()).into(),
        }
    }
}

fn locked(made: &Mutex<Made>) -> std::sync::MutexGuard<'_, Made> {
    made.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Blocks for as long as the program takes. `asks`: whether an output is open, answered by the operator.
fn work(job: &Job, folder: &Path, media_dir: &Path, made: &Mutex<Made>, asks: &UnboundedSender<mpsc::Sender<bool>>, stop: &AtomicBool) -> Result<Media, Problem> {
    let live = || {
        let (reply, answer) = mpsc::channel();
        if asks.unbounded_send(reply).is_err() {
            return true;
        }
        loop {
            match answer.recv_timeout(Duration::from_millis(50)) {
                Ok(live) => return live,
                // Quitting, the operator waits for this thread and can't answer.
                Err(RecvTimeoutError::Timeout) if !stop.load(Ordering::Relaxed) => {}
                Err(_) => return true,
            }
        }
    };
    let pages = |pdf: &Path| crate::media::probe(pdf, MediaKind::Pdf).map(|(_, pages)| pages);
    let computer = deck::Computer { programs: &deck::programs_for, run: &deck::run, pages: &pages, live: &live };
    let slides = match deck::takes(&job.src) {
        true => Some(deck::slides(&job.src, folder, &computer, stop)?),
        false => None,
    };
    let pdf = slides.as_ref().map_or(&job.src, |slides| &slides.pdf);
    let copied = media::copy_in(media_dir, pdf, |path| locked(made).file = Some(path.into()));
    if copied.is_err() {
        locked(made).file = None;
    }
    let media = copied.map_err(Problem::Disk)?;
    // The old slides make way for ones that all show at once.
    if job.into.is_some() && !stop.load(Ordering::Relaxed) {
        crate::media::prepare_pages(&media.path)?;
    }
    Ok(media)
}

/// PowerPoint takes no OpenDocument files, and isn't used on every system.
fn only_libreoffice(job: &Job) -> bool {
    !crate::platform::POWERPOINT || deck::is_open_document(&job.src)
}

/// `None` for a file the operator stopped.
fn why(job: &Job, problem: &Problem) -> Option<String> {
    let (name, replaces) = (job.file(), job.into.is_some());
    let save = || match replaces {
        true => t!("Save it as a PDF, then choose Replace file… again and pick the PDF."),
        false => t!("Save it as a PDF and drop the PDF here."),
    };
    let ask = |other: &'static str| match replaces {
        true => t!("Ask for the slides as a PDF, then choose Replace file… again and pick the PDF."),
        false => t!(other),
    };
    let (what, then) = match problem {
        Problem::Cancelled => return None,
        Problem::NoProgram => {
            let what = match only_libreoffice(job) {
                true => t!("Couldn't add \"%{name}\": this computer doesn't have LibreOffice.", name = name),
                false => t!("Couldn't add \"%{name}\": this computer doesn't have PowerPoint or LibreOffice.", name = name),
            };
            (what, ask(tk!("Ask for the slides as a PDF and drop the PDF here, or install LibreOffice after the service.")))
        }
        Problem::PowerPointWaits => (
            t!("Couldn't add \"%{name}\" while you're live: opening PowerPoint could cover your screen.", name = name),
            ask(tk!("Ask for the slides as a PDF and drop the PDF here, or try again when you aren't live.")),
        ),
        Problem::PowerPointAsks => {
            let then = match replaces {
                true => t!("Switch to PowerPoint, close any pop-up or end the slide show, then choose Replace file… again."),
                false => t!("Switch to PowerPoint, close any pop-up or end the slide show, then add the file again."),
            };
            (t!("Couldn't add \"%{name}\": PowerPoint is busy.", name = name), then)
        }
        Problem::PowerPoint(PowerPointTrouble::NotAllowed) => {
            let then = match replaces {
                true => t!("In System Settings → Privacy & Security → Automation, turn on Microsoft PowerPoint under Worship Badi. Then choose Replace file… again."),
                false => t!("In System Settings → Privacy & Security → Automation, turn on Microsoft PowerPoint under Worship Badi. Then add the file again."),
            };
            (t!("Couldn't add \"%{name}\": Worship Badi isn't allowed to use PowerPoint yet.", name = name), then)
        }
        Problem::PowerPoint(PowerPointTrouble::DidntOpen) => {
            let then = match replaces {
                true => t!("Open the file in PowerPoint to see why, then choose Replace file… again."),
                false => t!("Open the file in PowerPoint to see why, then add the file again."),
            };
            (t!("Couldn't add \"%{name}\": PowerPoint couldn't open it.", name = name), then)
        }
        Problem::PowerPoint(PowerPointTrouble::Gone) => {
            let then = match replaces {
                true => t!("Wait a moment, then choose Replace file… again."),
                false => t!("Wait a moment, then add the file again."),
            };
            (t!("Couldn't add \"%{name}\": PowerPoint closed or didn't start.", name = name), then)
        }
        Problem::Locked => {
            let then = match replaces {
                true => save(),
                false => t!("Save a copy without the password, or save it as a PDF, then drop it here."),
            };
            (t!("Couldn't add \"%{name}\": it is locked with a password.", name = name), then)
        }
        Problem::TooLarge => (t!("Couldn't add \"%{name}\": the file is too large.", name = name), save()),
        Problem::NoSlides => return Some(t!("Couldn't add \"%{name}\": it has no slides.", name = name).into()),
        Problem::TooManySlides => {
            (t!("Couldn't add \"%{name}\": it has too many slides.", name = name), t!("Split it into smaller files and try again."))
        }
        Problem::TookTooLong => (t!("Couldn't add \"%{name}\": it took too long, so it was stopped.", name = name), save()),
        Problem::Disk(e) => return Some(crate::diag::plain_error(e, Some(&t!("Couldn't add \"%{name}\"", name = name)))),
        Problem::Failed(_) if !deck::takes(&job.src) => {
            return Some(t!("Couldn't add \"%{name}\". The file may be damaged or in an unsupported format.", name = name).into());
        }
        Problem::Failed(_) => (t!("Couldn't add \"%{name}\". The file may be damaged.", name = name), save()),
    };
    Some(format!("{what} {then}"))
}

/// What the notice says once nothing waits any more. None when nothing was added.
fn told(added: &[Added]) -> Option<String> {
    let still = t!("Animations, video and sound won't play.");
    Some(match added {
        [] => return None,
        [one] => {
            let what = match one.slides {
                1 => t!("Added \"%{name}\" to Media (1 slide).", name = one.name),
                count => t!("Added \"%{name}\" to Media (%{count} slides).", name = one.name, count = count),
            };
            if one.told { what.into_owned() } else { format!("{what} {still}") }
        }
        many => format!("{} {still}", t!("Added %{count} files to Media.", count = many.len())),
    })
}

impl Operator {
    /// At launch, when nothing shows or makes any.
    pub(super) fn clear_decks(&self) {
        deck::clear(&deck::folder_of(self.db.file()));
        self.drop_replaced_files();
    }

    fn drop_replaced_files(&self) {
        if let Err(e) = self.db.drop_replaced_files() {
            log::error!("the files that were replaced in Media weren't deleted: {e:#}");
        }
    }

    /// On quitting: no program goes on behind the app, and nothing half done is left.
    pub(super) fn leave_decks(&mut self) {
        self.decks.waiting.clear();
        let mut still_copied = None;
        if let Some(now) = self.decks.now.take() {
            now.stop.store(true, Ordering::Relaxed);
            let ended = now.ended.recv_timeout(LEAVE_WITHIN) != Err(RecvTimeoutError::Timeout);
            if let Some(file) = locked(&now.made).file.take() {
                _ = std::fs::remove_file(&file);
                still_copied = (!ended).then_some(file);
            }
        }
        self.drop_replaced_files();
        if let Some(file) = still_copied
            && let Err(e) = self.db.drop_at_launch(&file)
        {
            log::error!("{} may stay in the media folder: {e:#}", file.display());
        }
    }

    pub(super) fn add_presentations(&mut self, paths: Vec<PathBuf>, told: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.add_jobs(paths.into_iter().map(|src| Job { src, into: None, told }), window, cx);
    }

    /// With those of a PDF or a presentation, once they are ready.
    pub(super) fn replace_slides(&mut self, id: i64, src: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.media_file(id).map(|m| m.name.clone()) else { return };
        self.add_jobs([Job { src, into: Some((id, name)), told: true }], window, cx);
    }

    fn add_jobs(&mut self, jobs: impl IntoIterator<Item = Job>, window: &mut Window, cx: &mut Context<Self>) {
        self.decks.waiting.extend(jobs);
        cx.notify();
        if self.decks.now.is_none() {
            self.next_deck(window, cx);
        }
    }

    fn next_deck(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let Some(job) = self.decks.waiting.pop_front() else {
            if let Some(message) = told(&std::mem::take(&mut self.decks.added)) {
                Notice::success(message).show(window, cx);
            }
            return;
        };
        let (stop, made) = (Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(Made::default())));
        let (asks, mut asked) = unbounded::<mpsc::Sender<bool>>();
        let (ends, ended) = mpsc::channel::<()>();
        let (folder, media_dir) = (deck::folder_of(self.db.file()), self.db.media_dir());
        let (own_job, own_stop, own_made) = (job.clone(), stop.clone(), made.clone());
        // Not one of the background threads: it waits for another program for up to two minutes.
        let started = std::thread::Builder::new().name("slides".into()).spawn(move || {
            let _ends = ends;
            let media = work(&own_job, &folder, &media_dir, &own_made, &asks, &own_stop);
            locked(&own_made).media = Some(media);
            drop(asks);
        });
        if let Err(e) = started {
            locked(&made).media = Some(Err(Problem::Failed(e.into())));
        }
        self.decks.now = Some(Now { job, stop, made, ended });
        cx.spawn_in(window, async move |this, cx| {
            // Until the thread drops its end.
            while let Some(reply) = asked.next().await {
                _ = this.update(cx, |this, cx| _ = reply.send(this.output_in_use(cx)));
            }
            _ = this.update_in(cx, |this, window, cx| this.deck_done(window, cx));
        })
        .detach();
    }

    fn deck_done(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Now { job, stop, made, .. }) = self.decks.now.take() else { return };
        let Made { file, media } = std::mem::take(&mut *locked(&made));
        let media = match media {
            _ if stop.load(Ordering::Relaxed) => Err(Problem::Cancelled),
            Some(media) => media,
            None => Err(Problem::Failed(anyhow!("the thread for it ended early"))),
        };
        match media {
            Ok(media) => match &job.into {
                Some((id, _)) => self.replace_file(*id, &media, window, cx),
                None => {
                    let saved = self.save_media(&media, cx);
                    if self.report(saved, window, cx).is_some() {
                        self.decks.added.push(Added { name: job.file(), slides: media.pages, told: job.told });
                        self.reload_media(window, cx);
                    }
                }
            },
            Err(problem) => {
                if let Some(file) = file {
                    _ = std::fs::remove_file(file);
                }
                self.deck_failed(job, &problem, window, cx);
            }
        }
        self.next_deck(window, cx);
    }

    fn deck_failed(&mut self, job: Job, problem: &Problem, window: &mut Window, cx: &mut Context<Self>) {
        let live = self.output_in_use(cx);
        if matches!(problem, Problem::NoProgram) && !live {
            return self.no_program(job, window, cx);
        }
        let Some(why) = why(&job, problem) else {
            let message = match &job.into {
                Some((_, name)) => t!("Stopped. \"%{name}\" wasn't replaced. The old slides are still there.", name = name),
                None => t!("Stopped. \"%{name}\" wasn't added.", name = job.file()),
            };
            return Notice::info(message).show(window, cx);
        };
        if !matches!(problem, Problem::NoProgram | Problem::PowerPointWaits) {
            log::error!("no slides of {}: {problem}", job.src.display());
        }
        let mut note = Notice::warning(why);
        if let Some((_, name)) = &job.into {
            note = note.title(t!("Couldn't replace \"%{name}\". The old slides are still there.", name = name));
        }
        if matches!(problem, Problem::PowerPointWaits) {
            let this = cx.entity().downgrade();
            note = note.action(t!("Try again"), move |window, cx| {
                _ = this.update(cx, |this, cx| this.add_jobs([job.clone()], window, cx));
            });
        } else if matches!(problem, Problem::PowerPoint(PowerPointTrouble::NotAllowed)) {
            note = note.action(t!("Open System Settings"), |_, cx| cx.background_spawn(async { crate::platform::open_permissions() }).detach());
        } else {
            note = note.stays();
        }
        note.show(window, cx);
    }

    /// One dialog for all of them: with several files dropped, each finds the same.
    fn no_program(&mut self, job: Job, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, blocked)) = &self.decks.no_program {
            blocked.update(cx, |blocked, _| blocked.jobs.push(job));
            return window.refresh();
        }
        let blocked = cx.new(|_| NoProgram { jobs: vec![job], looking: false, still: false });
        let (this, shown) = (cx.entity().downgrade(), blocked.clone());
        let id = dialog::open(None, window, cx, move |_, cx| {
            let NoProgram { jobs, looking, still } = shown.read(cx);
            let title = match &jobs[..] {
                [job] => t!("Can't add \"%{name}\" on this computer", name = job.file()),
                jobs => t!("Can't add %{count} files on this computer", count = jobs.len()),
            };
            let one_program = jobs.iter().all(only_libreoffice);
            let needs = match one_program {
                true if crate::platform::POWERPOINT => t!("Worship Badi needs LibreOffice (free) to add .odp files, even if you have PowerPoint."),
                true => t!("Worship Badi needs LibreOffice (free) to add these slides."),
                false => t!("Worship Badi needs PowerPoint or LibreOffice (free) to add PowerPoint files."),
            };
            let drop = jobs.iter().any(|job| job.into.is_none()).then(|| t!("Or save the slides as a PDF and drop the PDF here."));
            let replace = jobs.iter().any(|job| job.into.is_some());
            let replace = replace.then(|| t!("Or save the slides as a PDF, then choose Replace file… again and pick the PDF."));
            let needs = [Some(needs), drop, replace].into_iter().flatten().collect::<Vec<_>>().join(" ");
            let missing = match one_program {
                true => t!("LibreOffice still isn't found. Finish installing it, then try again."),
                false => t!("PowerPoint or LibreOffice still isn't found. Finish installing one, then try again."),
            };
            let body = v_flex()
                .gap_2()
                .typed(Type::Body)
                .child(words(needs))
                .when(*still, |d| d.child(dialog::problem(missing.into())));
            let asked = this.clone();
            let get = Button::new("get-libreoffice")
                .label(t!("Get LibreOffice"))
                .tooltip(t!("Opens the LibreOffice website in your browser"))
                .on_click(move |_, window, cx| {
                    if !asked.update(cx, |this, cx| this.no_program_live(window, cx)).unwrap_or(true) {
                        cx.open_url("https://www.libreoffice.org/download/");
                    }
                });
            let (again, left) = (this.clone(), this.clone());
            Dialog::new(title, body)
                .width(480.)
                .extra(get)
                .leave(t!("Close"))
                .on_leave(move |_, cx| _ = left.update(cx, |this, _| this.decks.no_program = None))
                .main(t!("Try again"), move |window, cx| {
                    _ = again.update(cx, |this, cx| this.look_again(window, cx));
                })
                .main_off(*looking)
        });
        self.decks.no_program = Some((id, blocked));
    }

    /// An output opened since: notices take the dialog's place, and no browser covers the operator's screen.
    fn no_program_live(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let live = self.output_in_use(cx);
        if live && let Some((id, blocked)) = self.decks.no_program.take() {
            window.close_dialog_by_id(id, cx);
            for job in blocked.read(cx).jobs.clone() {
                self.deck_failed(job, &Problem::NoProgram, window, cx);
            }
        }
        live
    }

    fn look_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, blocked)) = &self.decks.no_program else { return };
        if blocked.read(cx).looking {
            return;
        }
        let files: Vec<PathBuf> = blocked.update(cx, |blocked, _| {
            blocked.looking = true;
            blocked.jobs.iter().map(|job| job.src.clone()).collect()
        });
        cx.spawn_in(window, async move |this, cx| {
            let found = cx.background_spawn(async move { files.iter().any(|file| !deck::programs(file).is_empty()) }).await;
            _ = this.update_in(cx, |this, window, cx| {
                let Some((id, blocked)) = this.decks.no_program.take() else { return };
                if found {
                    window.close_dialog_by_id(id, cx);
                    let jobs = blocked.read(cx).jobs.clone();
                    return this.add_jobs(jobs, window, cx);
                }
                blocked.update(cx, |blocked, _| (blocked.looking, blocked.still) = (false, true));
                this.decks.no_program = Some((id, blocked));
                window.refresh();
            });
        })
        .detach();
    }

    /// Under the lists of every tab, as a file may be dropped on any.
    pub(super) fn render_adding(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let now = self.decks.now.as_ref()?;
        let doing = now.job.doing();
        let full = doing.clone();
        Some(
            v_flex()
                .flex_none()
                .mx(px(LIST_PAD))
                .pl(px(ROW_PAD))
                .py_2()
                .gap_1()
                .border_t_1()
                .border_color(cx.theme().border)
                .typed(Type::Small)
                .child(
                    crate::qa::watched(h_flex())
                        .gap_2()
                        .child(
                            div()
                                .id("adding")
                                .role(Role::Status)
                                .aria_label(doing.clone())
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis_middle()
                                .child(doing)
                                .tooltip(move |window, cx| Tooltip::new(full.clone()).build(window, cx)),
                        )
                        .child(
                            parts::chip(Button::new("stop-adding"), false)
                                .label(t!("Cancel"))
                                .disabled(now.stop.load(Ordering::Relaxed))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(now) = &this.decks.now {
                                        now.stop.store(true, Ordering::Relaxed);
                                    }
                                    cx.notify();
                                })),
                        ),
                )
                .children(self.deck_line().map(|line| div().text_color(crate::look::secondary(false, cx)).child(line))),
        )
    }

    fn deck_line(&self) -> Option<SharedString> {
        match self.decks.waiting.len() {
            0 => None,
            1 => Some(t!("Waiting: 1 more file").into()),
            count => Some(t!("Waiting: %{count} more files", count = count).into()),
        }
    }

    pub(super) fn qa_adding(&self, state: &mut crate::qa::State) {
        state.adding = self.decks.now.as_ref().map(|now| now.job.doing().to_string());
        state.adding_waiting = self.decks.waiting.len();
    }
}

#[cfg(test)]
mod tests {
    use crate::platform::PowerPointTrouble;
    use super::{Added, Job, Problem, told, why};

    fn added(name: &str, slides: u32, told: bool) -> Added {
        Added { name: name.into(), slides, told }
    }

    #[test]
    fn what_was_added_is_told_once() {
        assert_eq!(told(&[]), None);
        assert_eq!(told(&[added("A.pptx", 1, true)]).unwrap(), "Added \"A.pptx\" to Media (1 slide).");
        assert_eq!(told(&[added("A.ppt", 12, false)]).unwrap(), "Added \"A.ppt\" to Media (12 slides). Animations, video and sound won't play.");
        let two = told(&[added("A.ppt", 12, false), added("B.odp", 3, false)]).unwrap();
        assert_eq!(two, "Added 2 files to Media. Animations, video and sound won't play.");
    }

    #[test]
    fn a_failure_says_what_to_do_with_the_pdf() {
        let new = Job { src: "A.ppt".into(), into: None, told: false };
        let replaces = Job { into: Some((1, "Talk".into())), ..new.clone() };
        let failed = || Problem::Failed(anyhow::anyhow!("exit code 1"));
        for problem in [Problem::NoProgram, Problem::PowerPointWaits, Problem::Locked, Problem::TooLarge, Problem::TookTooLong, failed()] {
            let (new, replaces) = (why(&new, &problem).unwrap(), why(&replaces, &problem).unwrap());
            assert!(new.contains("here") && !new.contains("Replace file…"), "{new}");
            assert!(replaces.contains("choose Replace file… again") && !replaces.contains("here"), "{replaces}");
        }
    }

    #[test]
    fn trouble_with_powerpoint_is_told() {
        let new = Job { src: "A.ppt".into(), into: None, told: false };
        let replaces = Job { into: Some((1, "Talk".into())), ..new.clone() };
        for (problem, says) in [
            (Problem::PowerPointAsks, "PowerPoint is busy. Switch to PowerPoint, close any pop-up or end the slide show, then"),
            (Problem::PowerPoint(PowerPointTrouble::DidntOpen), "PowerPoint couldn't open it. Open the file in PowerPoint to see why, then"),
            (Problem::PowerPoint(PowerPointTrouble::Gone), "PowerPoint closed or didn't start. Wait a moment, then"),
        ] {
            assert_eq!(why(&new, &problem).unwrap(), format!("Couldn't add \"A.ppt\": {says} add the file again."));
            assert_eq!(why(&replaces, &problem).unwrap(), format!("Couldn't add \"A.ppt\": {says} choose Replace file… again."));
        }
        let allow = Problem::PowerPoint(PowerPointTrouble::NotAllowed);
        assert!(why(&new, &allow).unwrap().ends_with("turn on Microsoft PowerPoint under Worship Badi. Then add the file again."));
        assert!(why(&replaces, &allow).unwrap().ends_with("under Worship Badi. Then choose Replace file… again."));
    }

    #[test]
    fn powerpoint_is_named_only_where_it_is_used() {
        let missing = |name: &str| why(&Job { src: name.into(), into: None, told: false }, &Problem::NoProgram).unwrap();
        assert!(!missing("A.odp").contains("PowerPoint"));
        assert_eq!(missing("A.ppt").contains("PowerPoint"), crate::platform::POWERPOINT);
    }

    #[test]
    fn a_failure_names_what_the_file_needs() {
        let job = |name: &str| Job { src: name.into(), into: None, told: false };
        let failed = || Problem::Failed(anyhow::anyhow!("exit code 1"));
        assert!(why(&job("A.ppt"), &failed()).is_some_and(|why| why.contains("Save it as a PDF") && !why.contains("exit")));
        assert!(why(&job("A.pdf"), &failed()).is_some_and(|why| !why.contains("Save it as a PDF")));
        let full = Problem::Disk(std::io::Error::from(std::io::ErrorKind::StorageFull).into());
        assert_eq!(why(&job("A.ppt"), &full).unwrap(), "Couldn't add \"A.ppt\". The disk is full.");
        assert_eq!(why(&job("A.ppt"), &Problem::Cancelled), None);
    }
}
