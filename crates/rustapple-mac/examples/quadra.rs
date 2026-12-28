//! Runs a Quadra 800 without a window and follows commands from the standard
//! input, for trying out changes to the core (REQ-MAC-024).
//!
//! ```sh
//! cargo run --release -p rustapple-mac --example quadra -- ROM MEGABYTES CD DISK
//! ```
//!
//! A `-` stands for no CD or no disk. The commands, one per line, are `run
//! SECONDS`, `at X,Y`, `click`, `double`, `press`, `release`, `key HEX`, `shot
//! FILE.ppm`, `save FILE` and `quit`. The image files given at the start are
//! never changed.

use std::error::Error;
use std::io::BufRead;
use std::time::Instant;

use rustapple_mac::cd_drive::CdDrive;
use rustapple_mac::disk::HardDisk;
use rustapple_mac::quadra::{Quadra, QuadraConfig};
use rustapple_mac::rom::Rom;

/// Frames in one second of the machine, rounded.
const FRAMES: u32 = 67;

/// Lets the machine run for some frames and drops the sound (REQ-MAC-024).
fn run(machine: &mut Quadra, frames: u32) {
    for _ in 0..frames {
        machine.run_frame();
        machine.bus.sound.take_samples();
    }
}

/// Presses or releases the mouse button and gives the system time to notice
/// (REQ-MAC-019).
fn change_button(machine: &mut Quadra, is_down: bool) {
    machine.bus.adb.change_button(is_down);
    run(machine, 5);
}

/// Moves the pointer. The system refuses that at some moments, so this tries
/// repeatedly and says whether it worked (REQ-MAC-009).
fn point_at(machine: &mut Quadra, position: &str) -> Result<bool, Box<dyn Error>> {
    let (x, y) = position.split_once(',').ok_or("expected X,Y")?;
    let (x, y) = (x.parse()?, y.parse()?);
    for _ in 0..200 {
        if machine.point_at(x, y) {
            run(machine, 6);
            return Ok(true);
        }
        for _ in 0..500 {
            machine.step();
        }
    }
    Ok(false)
}

/// Saves the picture as a PPM file (REQ-MAC-023).
fn save_picture(machine: &Quadra, path: &str) -> Result<(), Box<dyn Error>> {
    let picture = machine.picture();
    let mut file = format!("P6 {} {} 255\n", picture.width, picture.height).into_bytes();
    for pixel in picture.rgba.chunks(4) {
        file.extend(&pixel[..3]);
    }
    Ok(std::fs::write(path, file)?)
}

/// Follows one command (REQ-MAC-024).
fn follow(machine: &mut Quadra, command: &str, argument: &str) -> Result<(), Box<dyn Error>> {
    match command {
        "run" => {
            let start = Instant::now();
            run(machine, argument.parse::<u32>()? * FRAMES);
            let seconds = start.elapsed().as_secs_f32();
            println!(
                "{seconds:.1} s, at {:08X}, {:?}",
                machine.cpu.pc,
                machine.cpu.activity()
            );
        }
        "at" => println!("moved: {}", point_at(machine, argument)?),
        "click" | "double" => {
            for _ in 0..if command == "double" { 2 } else { 1 } {
                change_button(machine, true);
                change_button(machine, false);
            }
        }
        "press" => change_button(machine, true),
        "release" => change_button(machine, false),
        "key" => {
            let key = u8::from_str_radix(argument, 16)?;
            for is_down in [true, false] {
                machine.bus.adb.change_key(key, is_down);
                run(machine, 5);
            }
        }
        "shot" => save_picture(machine, argument)?,
        "save" => {
            let disk = machine.bus.scsi.bus.disks[0].as_ref().ok_or("no disk")?;
            std::fs::write(argument, disk.to_image())?;
        }
        _ => println!("unknown command"),
    }
    Ok(())
}

/// Builds the machine from the arguments and reads commands until `quit`
/// (REQ-MAC-024).
fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [rom, megabytes, cd, disk] = arguments.as_slice() else {
        return Err("usage: quadra ROM MEGABYTES CD|- DISK|-".into());
    };
    let rom = Rom::quadra_from_image(std::fs::read(rom)?).map_err(|error| format!("{error:?}"))?;
    let config = QuadraConfig {
        megabytes: megabytes.parse()?,
        sample_rate: 44_100,
        seconds: 3_800_000_000,
    };
    let mut machine = Quadra::new(config, rom);
    let mut drive = CdDrive::default();
    if cd != "-" {
        drive.insert(std::fs::read(cd)?);
    }
    machine.bus.scsi.bus.cd = Some(drive);
    if disk != "-" {
        let disk = HardDisk::from_image(std::fs::read(disk)?);
        machine.bus.scsi.bus.disks[0] = Some(disk.map_err(|error| format!("{error:?}"))?);
    }
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        let (command, argument) = line.split_once(' ').unwrap_or((&line, ""));
        if command == "quit" {
            break;
        }
        if let Err(error) = follow(&mut machine, command, argument) {
            println!("{error}");
        }
    }
    Ok(())
}
