use crate::settings::SoundType;
use objc2::rc::Retained;
use objc2::AnyThread;
use objc2_app_kit::NSSound;
use objc2_foundation::NSData;
use std::cell::RefCell;

static GONG_START: &[u8] = include_bytes!("../assets/sounds/gong_start.wav");
static GONG_END: &[u8] = include_bytes!("../assets/sounds/gong_end.wav");
static BLIP_START: &[u8] = include_bytes!("../assets/sounds/blip_start.wav");
static BLIP_END: &[u8] = include_bytes!("../assets/sounds/blip_end.wav");
static BLOOP_START: &[u8] = include_bytes!("../assets/sounds/bloop_start.wav");
static BLOOP_END: &[u8] = include_bytes!("../assets/sounds/bloop_end.wav");
static PING_START: &[u8] = include_bytes!("../assets/sounds/ping_start.wav");
static PING_END: &[u8] = include_bytes!("../assets/sounds/ping_end.wav");
static SCIFI_START: &[u8] = include_bytes!("../assets/sounds/scifi_start.wav");
static SCIFI_END: &[u8] = include_bytes!("../assets/sounds/scifi_end.wav");

pub struct SoundPlayer {
    active_sound: RefCell<Option<Retained<NSSound>>>,
}

impl SoundPlayer {
    pub fn new() -> Self {
        Self {
            active_sound: RefCell::new(None),
        }
    }

    pub fn play_start(&self, sound_type: SoundType, volume: f32) {
        let bytes = match sound_type {
            SoundType::None => return,
            SoundType::Gong => GONG_START,
            SoundType::Blip => BLIP_START,
            SoundType::Bloop => BLOOP_START,
            SoundType::Ping => PING_START,
            SoundType::Scifi => SCIFI_START,
        };
        self.play_bytes(bytes, volume);
    }

    pub fn play_end(&self, sound_type: SoundType, volume: f32) {
        let bytes = match sound_type {
            SoundType::None => return,
            SoundType::Gong => GONG_END,
            SoundType::Blip => BLIP_END,
            SoundType::Bloop => BLOOP_END,
            SoundType::Ping => PING_END,
            SoundType::Scifi => SCIFI_END,
        };
        self.play_bytes(bytes, volume);
    }

    fn play_bytes(&self, bytes: &[u8], volume: f32) {
        if let Some(prev) = self.active_sound.borrow().as_ref() {
            prev.stop();
        }
        let data = NSData::with_bytes(bytes);
        if let Some(sound) = NSSound::initWithData(NSSound::alloc(), &data) {
            sound.setVolume(volume.clamp(0.0, 1.0));
            sound.play();
            *self.active_sound.borrow_mut() = Some(sound);
        }
    }
}
