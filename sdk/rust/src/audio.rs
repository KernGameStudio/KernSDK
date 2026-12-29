use crate::{audio, buffer, Result};

fn call(op: i32, args: [i32; 5]) -> Result<i32> {
    let [a, b, c, d, e] = args;
    let result = unsafe { audio(op, a, b, c, d, e) };
    if result < 0 {
        Err(result)
    } else {
        Ok(result)
    }
}

/// Queues a bounded, timestamped sequence. Dropping before play cancels it.
pub struct Sequence {
    armed: bool,
}
impl Sequence {
    pub fn begin() -> Result<Self> {
        call(1, [0; 5])?;
        Ok(Self { armed: false })
    }
    pub fn program(&mut self, channel: u8, program: u8) -> Result<()> {
        call(2, [channel.into(), program.into(), 0, 0, 0]).map(|_| ())
    }
    pub fn note(
        &mut self,
        ms: u32,
        channel: u8,
        key: u8,
        velocity: u8,
        duration_ms: u32,
    ) -> Result<()> {
        call(
            3,
            [
                ms as i32,
                channel.into(),
                key.into(),
                velocity.into(),
                duration_ms as i32,
            ],
        )
        .map(|_| ())
    }
    pub fn play(mut self) -> Result<i32> {
        let count = call(4, [0; 5])?;
        self.armed = true;
        Ok(count)
    }
}
impl Drop for Sequence {
    fn drop(&mut self) {
        if !self.armed {
            let _ = stop();
        }
    }
}
pub fn stop() -> Result<i32> {
    call(5, [0; 5])
}
pub fn pause() -> Result<i32> {
    call(6, [0; 5])
}
pub fn resume() -> Result<i32> {
    call(7, [0; 5])
}
pub fn samples() -> Result<i32> {
    call(8, [0; 5])
}
pub fn underruns() -> Result<i32> {
    call(9, [0; 5])
}

fn send(op: i32, arg: i32, bytes: &[u8]) -> Result<()> {
    crate::checked(unsafe { buffer(op, arg, bytes.as_ptr(), bytes.len() as u32) }).map(|_| ())
}
/// Hands over sampled instruments, at most 64 KiB. The host copies them and
/// keeps them until the program ends. `sdk/include/kern.h` has the format.
pub fn load_bank(bank: &[u8]) -> Result<()> {
    send(14, 0, bank)
}
/// Plays a song for the bank's instruments, once the one before has faded out.
/// Opens the sound if needed, which fails without a headset.
pub fn play_song(song: &[u8], fade_ms: u16) -> Result<()> {
    send(15, fade_ms.into(), song)
}
/// Plays a whole recording after `lead_ms` of silence, at most 10000. The file is
/// a path inside the app's package, or `internal://files/….opus` in its private
/// storage: Ogg Opus, mono, 12 kHz, CELT, 20 ms, 24 kb/s CBR. Reading and decoding
/// happen beside the game. Call `stop` first if anything else plays or has
/// played; until then only `pause`, `resume`, `samples`, `underruns` and `state` work.
pub fn play_recording(file: &str, lead_ms: u16) -> Result<()> {
    send(16, lead_ms.into(), file.as_bytes())
}
/// What the open sound does: 3 to 5 while it plays or is paused, more when it is
/// over. An error is why it broke off.
pub fn state() -> Result<i32> {
    call(10, [6, 0, 0, 0, 0])
}
/// Fades the song's second layer. It is silent whenever the sound opens.
pub fn layer(level: u8, ms: u16) -> Result<()> {
    call(13, [level.into(), ms.into(), 0, 0, 0]).map(|_| ())
}
/// One sound of the bank over whatever plays. At most eight can wait.
pub fn effect(instrument: u8, key: u8, gain: u8, ms: u16) -> Result<()> {
    let sound = i32::from(instrument) + 7;
    call(14, [sound, key.into(), gain.into(), ms.into(), 0]).map(|_| ())
}
/// Whether an open sound still reaches its headset, also while paused.
pub fn alive() -> bool {
    state().is_ok_and(|state| (3..=5).contains(&state))
}

/// Parse and start a PPQN SMF file. Native code copies events before returning.
pub fn play_midi(file: &[u8]) -> Result<i32> {
    if file.is_empty() || file.len() > 32768 {
        return Err(-22);
    }
    let result = unsafe { buffer(6, 0, file.as_ptr(), file.len() as u32) };
    if result < 0 {
        Err(result)
    } else {
        Ok(result)
    }
}
