//! Linux session bus adapter. Only the event loop ever touches App.
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_channel::{Receiver, Sender, bounded};
use futures_lite::future;
use mpris_server::{
    LoopStatus, Metadata, PlaybackStatus, PlayerInterface, Property, RootInterface, Server, Signal,
    Time, TrackId,
    zbus::{self, fdo},
};
use wavora_app::{App, app::TransportClock};
use wavora_domain::{PlaybackMode, PlaybackSpeed, PlaybackState, SkipDirection, Track};
use wavora_media::{ArtworkDiskCache, path_to_file_uri};

fn micros(ms: u64) -> i64 {
    i64::try_from(ms.saturating_mul(1000)).unwrap_or(i64::MAX)
}

fn track_id(track: &Track, generation: u64) -> TrackId {
    let uuid = track.id.to_string().replace('-', "_");
    TrackId::try_from(format!("/com/hihusky/wavora/track/{uuid}_{generation}"))
        .expect("UUID and generation form an object path")
}

#[derive(Clone, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "Independent MPRIS capability flags"
)]
struct Snapshot {
    track: Option<Arc<Track>>,
    lyrics: Option<Arc<str>>,
    duration: u64,
    selection: u64,
    timeline: u64,
    clock: TransportClock,
    status: PlaybackStatus,
    looping: LoopStatus,
    shuffle: bool,
    rate: f64,
    volume: f64,
    play: bool,
    seek: bool,
    next: bool,
    previous: bool,
}

impl Snapshot {
    fn read(app: &App, cached: Option<&Arc<Track>>) -> Self {
        let (selection, timeline) = app.transport_epochs();
        let track = app.current_track().map(|t| match cached {
            Some(old) if **old == *t => Arc::clone(old),
            _ => Arc::new(t.clone()),
        });
        Self {
            duration: if app.duration_ms == 0 {
                track.as_ref().map_or(0, |t| t.duration_ms)
            } else {
                app.duration_ms
            },
            track,
            lyrics: app.lyrics_text(),
            selection,
            timeline,
            clock: app.transport_clock(),
            status: match app.playback_state {
                PlaybackState::Playing | PlaybackState::Buffering => PlaybackStatus::Playing,
                PlaybackState::Paused => PlaybackStatus::Paused,
                PlaybackState::Stopped => PlaybackStatus::Stopped,
            },
            looping: if app.playback_mode == PlaybackMode::RepeatOne {
                LoopStatus::Track
            } else {
                LoopStatus::None
            },
            shuffle: app.playback_mode == PlaybackMode::Shuffle,
            rate: f64::from(app.playback_speed.as_f32()),
            volume: f64::from(app.volume),
            play: !app.tracks().is_empty(),
            seek: app.can_seek(),
            next: app.can_skip(SkipDirection::Next),
            previous: app.can_skip(SkipDirection::Previous),
        }
    }

    fn metadata(&self, cache: &ArtworkDiskCache) -> Metadata {
        let Some(t) = &self.track else {
            return Metadata::default();
        };
        let mut data = Metadata::builder()
            .trackid(track_id(t, self.selection))
            .title(&t.title)
            .artist([&t.artist])
            .album(&t.album)
            .url(t.uri.clone());
        if let Some(text) = &self.lyrics {
            data = data.lyrics(text.as_ref());
        }
        if self.duration > 0 {
            data = data.length(Time::from_micros(micros(self.duration)));
        }
        if let Some(hash) = t.artwork_hash
            && cache.contains(&hash)
        {
            data = data.art_url(path_to_file_uri(&cache.path_for(&hash)));
        }
        data.build()
    }

    #[allow(
        clippy::float_cmp,
        reason = "Publish exact changes in stored volume and discrete rate"
    )]
    fn changes(&self, old: &Self, cache: &ArtworkDiskCache) -> Vec<Property> {
        let mut changed = Vec::new();
        macro_rules! compare {
            ($field:ident, $property:ident) => {
                if self.$field != old.$field {
                    changed.push(Property::$property(self.$field));
                }
            };
        }
        compare!(status, PlaybackStatus);
        compare!(looping, LoopStatus);
        compare!(shuffle, Shuffle);
        compare!(rate, Rate);
        compare!(volume, Volume);
        compare!(play, CanPlay);
        compare!(play, CanPause);
        compare!(next, CanGoNext);
        compare!(previous, CanGoPrevious);
        compare!(seek, CanSeek);
        if self.selection != old.selection
            || self.track != old.track
            || self.lyrics != old.lyrics
            || self.duration != old.duration
        {
            changed.push(Property::Metadata(self.metadata(cache)));
        }
        changed
    }
}

enum Command {
    Play,
    Pause,
    Toggle,
    Stop,
    Next,
    Previous,
    Seek(i64),
    SetPosition(TrackId, i64),
    Volume(f32),
    Rate(PlaybackSpeed),
    Repeat(bool),
    Shuffle(bool),
}

impl Command {
    fn apply(self, app: &mut App) {
        match self {
            Self::Play => app.play(),
            Self::Pause => app.pause(),
            Self::Toggle => app.toggle_playback(),
            Self::Stop if app.playback_state != PlaybackState::Stopped => app.stop_playback(),
            Self::Next => app.skip_track(SkipDirection::Next),
            Self::Previous => app.skip_track(SkipDirection::Previous),
            Self::Seek(offset) if app.can_seek() => {
                let target = micros(app.transport_clock().position_ms()).saturating_add(offset);
                if target > micros(app.duration_ms) {
                    app.skip_track(SkipDirection::Next);
                } else {
                    app.seek_to_ms(target.max(0).cast_unsigned() / 1000);
                }
            }
            Self::SetPosition(id, pos)
                if app.can_seek()
                    && (0..=micros(app.duration_ms)).contains(&pos)
                    && app
                        .current_track()
                        .is_some_and(|t| track_id(t, app.transport_epochs().0) == id) =>
            {
                app.seek_to_ms(pos.cast_unsigned() / 1000);
            }
            Self::Volume(v) => {
                app.volume = v;
                app.apply_volume();
            }
            Self::Rate(speed) => app.set_playback_speed(speed),
            Self::Shuffle(true) => app.set_playback_mode(PlaybackMode::Shuffle),
            Self::Repeat(true) => app.set_playback_mode(PlaybackMode::RepeatOne),
            Self::Shuffle(false) if app.playback_mode == PlaybackMode::Shuffle => {
                app.set_playback_mode(PlaybackMode::Sequential);
            }
            Self::Repeat(false) if app.playback_mode == PlaybackMode::RepeatOne => {
                app.set_playback_mode(PlaybackMode::Sequential);
            }
            _ => {}
        }
    }
}

struct Request {
    command: Command,
    done: Sender<()>,
}

type Shared = Arc<Mutex<Snapshot>>;

struct Player {
    state: Shared,
    cache: ArtworkDiskCache,
    requests: Sender<Request>,
    wake: Box<dyn Fn() + Send + Sync>,
}

impl Player {
    fn snapshot(&self) -> Snapshot {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    async fn send(&self, command: Command) -> fdo::Result<()> {
        let (done, ack) = bounded(1);
        self.requests
            .try_send(Request { command, done })
            .map_err(|_| fdo::Error::Failed("Wavora is busy or closing".into()))?;
        (self.wake)();
        zruntime::SharedRuntime::current()
            .map_err(|e| fdo::Error::Failed(e.to_string()))?
            .timeout(Duration::from_secs(2), ack.recv())
            .await
            .map_err(|_| fdo::Error::Timeout("Wavora did not respond".into()))?
            .map_err(|_| fdo::Error::Failed("Wavora closed".into()))
    }
}

pub struct Session {
    requests: Receiver<Request>,
    state: Shared,
    changed: Sender<()>,
    shutdown: Sender<()>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Session {
    pub fn start(app: &App, wake: impl Fn() + Send + Sync + 'static) -> Option<Self> {
        let initial = Snapshot::read(app, None);
        let state = Arc::new(Mutex::new(initial.clone()));
        let (tx, requests) = bounded(32);
        let (changed, updates) = bounded(1);
        let (shutdown, stop) = bounded(1);
        let player = Player {
            state: Arc::clone(&state),
            requests: tx,
            wake: Box::new(wake),
            cache: ArtworkDiskCache::new(app.artwork_cache_dir()),
        };
        let worker = std::thread::Builder::new()
            .name("wavora-mpris".into())
            .spawn(move || {
                zruntime::block_on(future::or(
                    async {
                        if let Err(error) = serve(player, updates, initial).await {
                            eprintln!("MPRIS unavailable: {error}");
                        }
                    },
                    async {
                        let _ = stop.recv().await;
                    },
                ));
            })
            .map_err(|error| eprintln!("Cannot start MPRIS: {error}"))
            .ok()?;
        Some(Self {
            requests,
            state,
            changed,
            shutdown,
            worker: Some(worker),
        })
    }

    pub fn dispatch(&self, app: &mut App) -> bool {
        let mut applied = false;
        for _ in 0..self.requests.len() {
            let Ok(request) = self.requests.try_recv() else {
                break;
            };
            if !request.done.is_closed() {
                request.command.apply(app);
                applied = true;
                self.publish(app);
                let _ = request.done.try_send(());
            }
        }
        applied
    }

    pub fn publish(&self, app: &App) {
        if self.changed.is_closed() {
            return;
        }
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let next = Snapshot::read(app, state.track.as_ref());
        // Property queries need fresh anchors, ordinary clock ticks never signal.
        state.clock = next.clock;
        if *state != next {
            *state = next;
            drop(state);
            let _ = self.changed.try_send(());
        }
    }
}

impl wavora_platform::MediaSession for Session {
    fn dispatch(&mut self, app: &mut App) -> bool {
        Self::dispatch(self, app)
    }

    fn publish(&mut self, app: &App) {
        Self::publish(self, app);
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.requests.close();
        self.shutdown.close();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

async fn serve(player: Player, updates: Receiver<()>, mut old: Snapshot) -> zbus::Result<()> {
    let server = Server::new(&format!("wavora.instance{}", std::process::id()), player).await?;
    while updates.recv().await.is_ok() {
        let new = server.imp().snapshot();
        let changes = new.changes(&old, &server.imp().cache);
        if !changes.is_empty() {
            server.properties_changed(changes).await?;
        }
        if new.timeline != old.timeline && new.timeline != new.selection && new.seek {
            server
                .emit(Signal::Seeked {
                    position: Time::from_micros(micros(new.clock.position_ms())),
                })
                .await?;
        }
        old = new;
    }
    Ok(())
}

fn unsupported() -> fdo::Error {
    fdo::Error::NotSupported("This operation is unavailable in Wavora".into())
}

#[allow(
    clippy::unused_async_trait_impl,
    reason = "Match the async MPRIS interface signatures"
)]
impl RootInterface for Player {
    async fn raise(&self) -> fdo::Result<()> {
        Err(unsupported())
    }
    async fn quit(&self) -> fdo::Result<()> {
        Err(unsupported())
    }
    async fn can_quit(&self) -> fdo::Result<bool> {
        Ok(false)
    }
    async fn fullscreen(&self) -> fdo::Result<bool> {
        Err(unsupported())
    }
    async fn set_fullscreen(&self, _: bool) -> zbus::Result<()> {
        Err(unsupported().into())
    }
    async fn can_set_fullscreen(&self) -> fdo::Result<bool> {
        Ok(false)
    }
    async fn can_raise(&self) -> fdo::Result<bool> {
        Ok(false)
    }
    async fn has_track_list(&self) -> fdo::Result<bool> {
        Ok(false)
    }
    async fn identity(&self) -> fdo::Result<String> {
        Ok("Wavora".into())
    }
    async fn desktop_entry(&self) -> fdo::Result<String> {
        Ok("com.hihusky.wavora".into())
    }
    async fn supported_uri_schemes(&self) -> fdo::Result<Vec<String>> {
        Ok(vec![])
    }
    async fn supported_mime_types(&self) -> fdo::Result<Vec<String>> {
        Ok(vec![])
    }
}

#[allow(
    clippy::unused_async_trait_impl,
    reason = "Match the async MPRIS interface signatures"
)]
impl PlayerInterface for Player {
    async fn next(&self) -> fdo::Result<()> {
        self.send(Command::Next).await
    }
    async fn previous(&self) -> fdo::Result<()> {
        self.send(Command::Previous).await
    }
    async fn pause(&self) -> fdo::Result<()> {
        self.send(Command::Pause).await
    }
    async fn play_pause(&self) -> fdo::Result<()> {
        if !self.snapshot().play {
            return Err(unsupported());
        }
        self.send(Command::Toggle).await
    }
    async fn stop(&self) -> fdo::Result<()> {
        self.send(Command::Stop).await
    }
    async fn play(&self) -> fdo::Result<()> {
        self.send(Command::Play).await
    }
    async fn seek(&self, offset: Time) -> fdo::Result<()> {
        self.send(Command::Seek(offset.as_micros())).await
    }
    async fn set_position(&self, id: TrackId, position: Time) -> fdo::Result<()> {
        self.send(Command::SetPosition(id, position.as_micros()))
            .await
    }
    async fn open_uri(&self, _: String) -> fdo::Result<()> {
        Err(unsupported())
    }
    async fn playback_status(&self) -> fdo::Result<PlaybackStatus> {
        Ok(self.snapshot().status)
    }
    async fn loop_status(&self) -> fdo::Result<LoopStatus> {
        Ok(self.snapshot().looping)
    }
    async fn set_loop_status(&self, value: LoopStatus) -> zbus::Result<()> {
        if value == LoopStatus::Playlist {
            return Err(unsupported().into());
        }
        Ok(self
            .send(Command::Repeat(value == LoopStatus::Track))
            .await?)
    }
    async fn rate(&self) -> fdo::Result<f64> {
        Ok(self.snapshot().rate)
    }
    async fn set_rate(&self, value: f64) -> zbus::Result<()> {
        if value == 0.0 {
            return Ok(self.pause().await?);
        }
        if !(0.5..=2.0).contains(&value) {
            return Err(fdo::Error::InvalidArgs("Rate must be between 0.5 and 2".into()).into());
        }
        let distance = |speed: &PlaybackSpeed| (f64::from(speed.as_f32()) - value).abs();
        let speed = PlaybackSpeed::ALL
            .into_iter()
            .min_by(|a, b| distance(a).total_cmp(&distance(b)))
            .unwrap_or_default();
        Ok(self.send(Command::Rate(speed)).await?)
    }
    async fn shuffle(&self) -> fdo::Result<bool> {
        Ok(self.snapshot().shuffle)
    }
    async fn set_shuffle(&self, value: bool) -> zbus::Result<()> {
        Ok(self.send(Command::Shuffle(value)).await?)
    }
    async fn metadata(&self) -> fdo::Result<Metadata> {
        Ok(self.snapshot().metadata(&self.cache))
    }
    async fn volume(&self) -> fdo::Result<f64> {
        Ok(self.snapshot().volume)
    }
    #[allow(
        clippy::cast_possible_truncation,
        reason = "MPRIS sends doubles, App stores unit gain as f32"
    )]
    async fn set_volume(&self, value: f64) -> zbus::Result<()> {
        if !value.is_finite() {
            return Err(fdo::Error::InvalidArgs("Volume must be finite".into()).into());
        }
        Ok(self
            .send(Command::Volume(value.clamp(0.0, 1.0) as f32))
            .await?)
    }
    async fn position(&self) -> fdo::Result<Time> {
        Ok(Time::from_micros(micros(
            self.snapshot().clock.position_ms(),
        )))
    }
    async fn minimum_rate(&self) -> fdo::Result<f64> {
        Ok(0.5)
    }
    async fn maximum_rate(&self) -> fdo::Result<f64> {
        Ok(2.0)
    }
    async fn can_go_next(&self) -> fdo::Result<bool> {
        Ok(self.snapshot().next)
    }
    async fn can_go_previous(&self) -> fdo::Result<bool> {
        Ok(self.snapshot().previous)
    }
    async fn can_play(&self) -> fdo::Result<bool> {
        Ok(self.snapshot().play)
    }
    async fn can_pause(&self) -> fdo::Result<bool> {
        Ok(self.snapshot().play)
    }
    async fn can_seek(&self) -> fdo::Result<bool> {
        Ok(self.snapshot().seek)
    }
    async fn can_control(&self) -> fdo::Result<bool> {
        Ok(true)
    }
}

#[cfg(test)]
mod tests;
