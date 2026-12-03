pub mod audio;
pub mod library;
pub mod player;
pub mod preferences;
mod relay;
pub mod updates;

pub const COVERS: [&[u8]; 5] = [
    include_bytes!("../assets/covers/liberty.png"),
    include_bytes!("../assets/covers/emotion.png"),
    include_bytes!("../assets/covers/flash.png"),
    include_bytes!("../assets/covers/blues.png"),
    include_bytes!("../assets/covers/honey.png"),
];
