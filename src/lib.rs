pub mod apartment;
pub mod audio;
pub mod library;
pub mod player;
pub mod preferences;
mod relay;
pub mod updates;

macro_rules! covers {
    ($($id:literal),+ $(,)?) => {
        &[$(($id, include_bytes!(concat!("../assets/covers/", $id, ".png")).as_slice())),+]
    };
}

pub const COVERS: &[(&str, &[u8])] = covers![
    "dirty-south-classics",
    "emotion-98-3",
    "flash-fm",
    "gloriana-blues-radio",
    "honey-fm",
    "afrobank-fm",
    "back-country-radio",
    "circoloco-records-radio",
    "cocoteo-fm",
    "kaleidoscope-fm",
    "leonida-jazz-radio",
    "radio-la-ola",
    "radio-on-u",
    "stockyard-fm",
    "symphony-fm",
    "the-chamber-106-6",
    "the-sniper-of-la-perle",
    "the-vault-radio",
    "the-wipe",
    "v-rock",
    "vcrr",
    "vice-city-fm",
    "wktt",
    "worldwide-fm",
];
