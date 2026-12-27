# RustApple II architecture

This document describes how RustApple II is divided and how data moves through it. The requirements it refers to are in [requirements.md](requirements.md), which also records what is working today. Parts of the design described here that have no code yet are named as such.

## Crates

The workspace has two crates. The dependency goes one way only: the frontend knows about the core, and the core knows nothing about the frontend.

```mermaid
flowchart TD
    subgraph frontends [Frontends]
        desktop[rustapple-desktop]
        mobile[rustapple-mobile, future]
    end
    ui[rustapple-ui, future shared Slint components]
    core[rustapple-core]
    desktop --> core
    mobile --> core
    desktop -.-> ui
    mobile -.-> ui
```

`rustapple-core` is the Apple II itself. It holds the processor, memory, soft switches, keyboard latch, speaker, drives and framebuffer. It uses only the Rust standard library and has no access to files, clocks, windows or sound devices (REQ-PLAT-001). Everything it needs arrives as an argument, which makes a run repeatable and easy to test.

`rustapple-desktop` is the program the user starts. It owns the Slint window, decides when to run the next frame, translates key presses, and reports faults. It also owns the file dialogs and the sound device.

## Inside the core

`Machine` is the type a frontend uses. It contains a `Cpu`, a `SystemBus` and a `FrameBuffer`. The bus owns `Memory` and all the devices that the processor reaches through addresses, including the `DiskController` with its two `DiskDrive` values.

The processor does not know what it is connected to. It runs against the `Bus` trait, which has one method to read a byte and one to write a byte. In the machine this is the `SystemBus`. In processor tests it is a plain array. Reads take `&mut self` because on an Apple II a read can change the machine: reading `$C030` clicks the speaker, and reading `$C050` turns on graphics.

Time is measured in processor cycles. The processor finishes an instruction and reports its cycle count, and the bus then moves its devices forward by that amount. This gives instruction accuracy, not cycle accuracy: a speaker flip takes effect at the start of its instruction, up to a few microseconds early. That is enough for this stage. The Disk II is modelled one byte at a time, and a byte lasts 32 cycles, so it tolerates the difference. Finer timing could be added by letting the `Bus` trait report each cycle, without changing the frontend.

## Memory and ROM

`SystemRom` accepts an image of 12K or 16K and works out the `Model` from identification bytes that Apple placed in the ROM. The model then decides everything else: which processor to use, whether the IIe switches respond, and which characters exist. There is no separate setting that could disagree with the ROM.

`Memory` holds two banks of 64K, the ROM and the language card. It does not know why a bank is chosen. That is the task of `BankSwitches`, which turns an address and the state of the IIe switches into a `Bank`. On older models the switches never change, so the second bank is never reached. The video circuit does not use these switches and names its bank directly.

```mermaid
flowchart TD
    access[Processor reads an address] --> area{Which area?}
    area -- "$0000 to $BFFF" --> banks[BankSwitches choose main or auxiliary RAM]
    area -- "$C000 to $C0FF" --> switches[Soft switch or device answers]
    area -- "$C100 to $CFFF" --> firmware{IIe firmware selected?}
    area -- "$D000 to $FFFF" --> card{Language card reads RAM?}
    firmware -- Yes --> internal[Firmware from the system ROM]
    firmware -- No --> slot{Card with a ROM in the slot?}
    slot -- Yes --> cardrom[ROM of the Disk II controller]
    slot -- No --> floating[Floating bus]
    switches -. nothing there .-> floating
    card -- Yes --> banks
    card -- No --> rom[BASIC and monitor in the system ROM]
```

The floating bus is the byte that the video circuit is fetching at that moment. The `scanner` module computes its address from the position in the frame. Some programs use it to follow the beam.

What happens between loading a ROM and the BASIC prompt is described in the [ROM guide](roms.md).

## The picture

`Screen` draws one line at a time from memory, the display switches and the type of monitor. Every line has 560 dots. For each dot it computes both the signal that a monochrome monitor would show and the colour that a colour monitor would make of it. `Machine` draws a line as soon as the processor has passed its end, so a program can mix display modes on one screen.

## The host interface

Three traits connect the core to a frontend (REQ-PLAT-004). `InputSource` is asked for an `InputState` at the start of each frame. `VideoOutput` receives the finished `FrameBuffer`. `AudioOutput` receives a slice of samples. A frontend passes all three to `Machine::run_frame`.

The traits work a frame at a time, so a frontend can wrap whatever its platform offers and the core never waits for it. The desktop's audio output copies the samples to a queue, and the sound device's own thread reads from there.

## The frame loop

The frontend's timer fires more often than the Apple II draws frames. On each tick the frame pacer compares the time that has passed with the length of an Apple II frame, about 16.7 milliseconds, and says how many frames are due. The usual answer is zero or one.

```mermaid
flowchart TD
    tick[Slint timer fires] --> running{Machine running?}
    running -- No --> idle[Wait for next tick]
    running -- Yes --> due{Is a frame due?}
    due -- No --> idle
    due -- Yes --> input[Poll InputSource and update keyboard latch and buttons]
    input --> step[CPU executes one instruction]
    step --> fault{Unsupported opcode?}
    fault -- Yes --> stop[Pause and show the fault]
    fault -- No --> advance[Advance devices and speaker by the cycles used]
    advance --> lines[Draw the lines the beam has finished]
    lines --> done{Frame's cycles used up?}
    done -- No --> step
    done -- Yes --> video[Pass the frame to VideoOutput]
    video --> audio[Pass buffered samples to AudioOutput]
    audio --> due
    video -. Slint image .-> present[Slint draws the window]
```

The emulator runs on the user interface thread, since a frame takes far less time to emulate than to display. If that changes, `Machine` can move to a worker thread, because it owns all its data and shares nothing.

## Loading a disk

The frontend handles the file and the core handles its contents. This split matters on mobile systems, where a document picker may give access to bytes without giving a usable path. The same path serves ROM files, which are recognised by their size, and files named on the command line.

```mermaid
flowchart TD
    click[User clicks a drive] --> picker[Frontend opens the system file picker]
    picker --> chosen{File chosen?}
    chosen -- No --> unchanged[Leave the drive as it was]
    chosen -- Yes --> read[Frontend reads the bytes]
    read --> readable{Read succeeded?}
    readable -- No --> error[Show the reason in the status bar]
    readable -- Yes --> format{Known extension?}
    format -- No --> error
    format -- Yes --> size{Size right for the format?}
    size -- No --> error
    size -- Yes --> insert[Insert the image into the DiskDrive]
    insert --> controller[Disk II controller reads it when the program asks]
```

The image is checked completely before the drive is touched, so a bad file never replaces a good disk.

Sector images hold only the data, while the controller expects what the drive head would read. `DiskImage::track` therefore encodes a track with its gaps, headers and checksums when the head arrives there. Nibble images already contain that form.

## The user interface

The interface is written in Slint. `MainWindow` arranges the components and passes everything on to Rust. The components keep no state about the machine. They receive properties and report clicks through callbacks.

```mermaid
flowchart TD
    window[MainWindow] --> toolbar[Toolbar]
    window --> display[Display]
    window --> status[StatusBar]
    window --> about[AboutPanel]
    toolbar --> button[IconButton]
    toolbar --> drive[DriveSlot]
    drive --> button
    theme[Theme] -. colours and sizes .-> window
    theme -.-> toolbar
    theme -.-> display
    theme -.-> status
    theme -.-> about
    window -- callbacks --> session[Session in app.rs]
    session -- properties --> window
    session --> emulator[Emulator]
    emulator --> machine[Machine in the core]
```

`Theme` holds all colours and measurements, so the look can be changed in one place. No component takes the keyboard focus except the window's own key handler, because typing belongs to the emulated machine.

`Display` works in device pixels and scales without smoothing. By default it uses the largest 4:3 picture that fits. With integer scaling it uses the largest whole multiple of the framebuffer, whose lines are always drawn twice as high as its dots are wide.

## Adding mobile frontends

A `rustapple-mobile` crate will sit beside the desktop crate and depend on the same core. It will supply its own `InputSource`, fed by an on-screen keyboard and touch controls, and its own `AudioOutput`. It will use the platform's document picker, and it must pause the machine when the system sends the application to the background. None of this requires a change in the core (REQ-PLAT-003).

The Slint files are arranged with sharing in mind. The components in `crates/rustapple-desktop/ui/components` do not depend on the main window, which arranges them for a desktop. When the mobile crate is started, the components will move to a `rustapple-ui` crate, together with the code that turns a `FrameBuffer` into a Slint image, and each frontend will keep only its own window layout. Creating that crate now would mean guessing what the mobile layout needs.

Slint supports Android through an activity backend and iOS through its winit backend. Both start the program differently from a desktop system, so the entry point stays in the frontend crate.

## Errors

The core returns typed errors and does not log or panic on bad input. The frontend decides how to tell the user. A processor fault leaves the machine stopped at the faulting instruction, where its state can be inspected, and a reset starts it again.
