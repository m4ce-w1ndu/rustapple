# RustApple architecture

This document describes how RustApple is divided and how data moves through it. The requirements it refers to are in [requirements.md](requirements.md), which also records what is working today. Parts of the design described here that have no code yet are named as such.

## Crates

The workspace has a frontend and a core for each family of computers. The dependency goes one way only: the frontend knows about the cores, and they know nothing about the frontend or about each other.

```mermaid
flowchart TD
    subgraph frontends [Frontends]
        desktop[rustapple-desktop]
        mobile[rustapple-mobile, future]
    end
    core[rustapple-core]
    mac[rustapple-mac]
    desktop --> core
    desktop --> mac
    mobile -.-> core
```

`rustapple-core` is the Apple II itself. It holds the processor, memory, soft switches, keyboard latch, speaker, drives and framebuffer. It also holds the tools that look into the machine: the description of the instruction set, the disassembler, the assembler, the debugger and the names of the memory regions. It uses only the Rust standard library and has no access to files, clocks, windows or sound devices (REQ-PLAT-001). Everything it needs arrives as an argument, which makes a run repeatable and easy to test.

`rustapple-mac` is the Macintosh with a 68k processor, with the Macintosh Plus and the Macintosh IIci. It follows the same rules as `rustapple-core` and shares no code with it, because the two families have hardly anything in common. In the desktop program, `Macintosh` in `macintosh.rs` is to it what `Emulator` is to the Apple II core, and the session has one or the other (REQ-UI-020).

`rustapple-desktop` is the program the user starts. It owns the Slint window and the launcher, keeps the profiles, decides when to run the next frame, translates key presses, and reports faults. It also owns the file dialogs and the sound device.

## Inside the core

`Machine` is the type a frontend uses. It contains a `Cpu`, a `SystemBus` and a `FrameBuffer`. The bus owns `Memory` and all the devices that the processor reaches through addresses, including the `DiskController` with its two `DiskDrive` values and the `HardDisk` controller with its two volumes. `SlotLayout` says which card is in which slot, and `MachineConfig` brings the layout together with the memory size and what to start from.

The processor does not know what it is connected to. It runs against the `Bus` trait, which has one method to read a byte and one to write a byte. In the machine this is the `SystemBus`. In processor tests it is a plain array. Reads take `&mut self` because on an Apple II a read can change the machine: reading `$C030` clicks the speaker, and reading `$C050` turns on graphics.

Time is measured in processor cycles. The processor finishes an instruction and reports its cycle count, and the bus then moves its devices forward by that amount. This gives instruction accuracy, not cycle accuracy: a speaker flip takes effect at the start of its instruction, up to a few microseconds early. That is enough for this stage. The Disk II is modelled one byte at a time, and a byte lasts 32 cycles, so it tolerates the difference. Finer timing could be added by letting the `Bus` trait report each cycle, without changing the frontend.

## Inside the Macintosh core

`Machine` contains a `Cpu`, a `SystemBus`, the `Sound` and the last finished `Frame`. The processor reaches everything through the `Bus` trait, as in the Apple II core, but in bytes and words with 24-bit addresses.

Every access to the bus costs four cycles, and the function that makes the access counts them. An instruction only adds the time in which the chip calculates without using the bus. This keeps the timing of the many addressing modes out of the individual instructions. An instruction that cannot finish returns an `Exception`, which the `?` operator carries to the one place that handles it.

```mermaid
flowchart TD
    cpu[Cpu executes an instruction] --> bus[SystemBus]
    bus --> memory[RAM and ROM]
    bus --> via[Via: timers and ports]
    bus --> serial[Serial]
    bus --> iwm[Iwm: floppy disks]
    bus --> scsi[Scsi: hard disks]
    via --- clock[Clock]
    via --- keyboard[Keyboard]
    mouse[Mouse] --> serial
    mouse --> via
    cpu -- cycles --> line[Machine finishes lines]
    line --> picture[Draw a line of the picture]
    line --> sound[Play a byte of sound]
    line --> blank[Report the vertical blank]
```

The floppy disk controller is in three layers. `Iwm` has the switches that programs see and the drives behind them. `Floppy` knows the sectors and the image file. The module `gcr` turns sectors into the bytes that pass the head and back. After writing, all undamaged sectors of the track go back to the image (REQ-MAC-012).

`Scsi` contains the controller and the disks on its bus. The program moves the signals of the bus one by one, so the disk follows them as a small state machine: it is selected, takes a command, moves data, and reports the result (REQ-MAC-013).

`Iici` is the second machine. It has the same processor type as the 68030, whose `Cpu` translates addresses in `paging.rs` before they reach the bus, and it shares the interface adapter, the clock, the serial ports and the disk controllers with the Macintosh Plus. `Adb` replaces the keyboard and the mouse, `SoundChip` replaces the sound buffer, and `VideoController` collects the interrupts and says how many bits a pixel has. The picture lies at the start of the first bank of memory, and `Palette` gives it its colours. An address where no device answers makes `take_fault` return true, which the processor turns into an exception. The ROM finds empty slots that way (REQ-MAC-018).

The hard disks and the conversation on their bus are in `disk.rs`, apart from the controller in `scsi.rs`, so that a machine with another controller can use the same disks (REQ-MAC-013). `Model::M68040` selects the third processor. It shares the instructions with the 68030, and `paging040.rs` holds its simpler tables (REQ-MAC-021).

`Quadra` is the third machine and uses the 68040. `Scsi96` connects the disks of `disk.rs` to its bus, and `Dafb` holds the memory and the registers of the picture. The program places the banks of memory itself, so `memory_region` looks for the bank that begins closest below an address (REQ-MAC-022, REQ-MAC-023, REQ-MAC-024). `CdDrive` is a device beside the hard disks. It answers each command with a value that says what follows, and `DiskBus` leads the conversation (REQ-MAC-025).

The processor is an interpreter: it reads, decodes and executes one instruction after the other, and translates nothing to code of the host. Three things keep it fast. Every access asks a cache for the place of its page and looks at the tables only if it is missing there. An error is only a small value, and `Cpu` keeps its details. The devices of the Macintosh IIci lag behind by at most 64 cycles and catch up before the program uses one of them (REQ-MAC-016, REQ-MAC-018).

Some programs measure time by reading the interface adapter, whose clock is much slower than the processor. Each such access therefore costs additional cycles, without which the start chime would be too short (REQ-MAC-018, REQ-MAC-020).

The ROM ignores a hard disk without a driver. For images that hold only a file system, the `volume` module therefore puts a few blocks in front, among them a driver written for this project in `driver/driver.s`. These blocks exist only in memory and are never saved (REQ-MAC-014). The module `blank_volume` writes an empty file system, which the launcher uses for new hard disks (REQ-MAC-026).

Both kinds of machine implement `DiskHost`, through which `Disks` finds changed disks and saves them. That way the rules for saving exist only once (REQ-DISK-004). Unlike the Apple II, the Macintosh ejects disks by itself. Such a disk waits in its drive until its changes are saved or given up.

The host's pointer moves freely, while a real mouse only reports steps. So the pointer is put at its place through the variables of the system, once that has set them up (REQ-MAC-009).

The beam sets the rhythm. A line takes 352 cycles. With each one, the machine draws a line of the picture and plays one byte of sound, because the real hardware fetches both from memory at that moment (REQ-MAC-007, REQ-MAC-011). The interface adapter runs at a tenth of the processor's speed.

## Memory and ROM

`SystemRom` accepts an image of 12K or 16K and works out the `Model` from identification bytes that Apple placed in the ROM. The model then decides everything else: which processor to use, whether the IIe switches respond, and which characters exist. There is no separate setting that could disagree with the ROM.

`Memory` holds up to seventeen banks of 64K, the ROM and the language card. One bank is main memory. The others are auxiliary memory, of which a memory expansion shows one at a time through a register at `$C073`. It does not know why a bank is chosen. That is the task of `BankSwitches`, which turns an address and the state of the IIe switches into a `Bank`. On older models the switches never change, so the second bank is never reached. The video circuit does not use these switches and names its bank directly.

```mermaid
flowchart TD
    access[Processor reads an address] --> area{Which area?}
    area -- "$0000 to $BFFF" --> banks[BankSwitches choose main or auxiliary RAM]
    area -- "$C000 to $C0FF" --> switches[Soft switch or device answers]
    area -- "$C100 to $CFFF" --> firmware{IIe firmware selected?}
    area -- "$D000 to $FFFF" --> card{Language card reads RAM?}
    firmware -- Yes --> internal[Firmware from the system ROM]
    firmware -- No --> slot{Card with a ROM in the slot?}
    slot -- Yes --> cardrom[ROM of the card]
    slot -- No --> floating[Floating bus]
    switches -. nothing there .-> floating
    card -- Yes --> banks
    card -- No --> rom[BASIC and monitor in the system ROM]
```

The floating bus is the byte that the video circuit is fetching at that moment. The `scanner` module computes its address from the position in the frame. Some programs use it to follow the beam.

The built-in ROM is not a file but a program. Its source is in `crates/rustapple-core/rom`, and the project's own assembler translates it the first time it is needed. It contains the start screen with the logo, an integer BASIC, and the entry points that short machine programs use most. The firmware of the hard disk controller is made in the same way. Both were written for this project (REQ-MAINT-005).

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

The frontend handles the file and the core handles its contents. This split matters on mobile systems, where a document picker may give access to bytes without giving a usable path. The same path serves hard disk images and ROM files. The latter are recognised by their size.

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
    size -- Yes --> insert[Insert the image into the drive]
    insert --> controller[Its controller reads it when the program asks]
```

The image is checked completely before the drive is touched, so a bad file never replaces a good disk.

Sector images hold only the data, while the controller expects what the drive head would read. `DiskImage::track` therefore encodes a track with its gaps, headers and checksums when the head arrives there. Nibble images already contain that form. The hard disk controller works in blocks of 512 bytes and needs no encoding.

## Saving a disk

A program writes to a floppy disk byte by byte. `DiskDrive` keeps the track under the head in the form the program sees, and `DiskImage` takes it back when the head leaves, when the disk is ejected, or when the host asks for the image (REQ-DISK-004). For a sector image this means decoding the track. A sector counts only if its header and its checksum are right, so a program that is interrupted leaves the old contents in place. A track without the usual sectors cannot be stored in a sector image, and the image remembers that for a warning. A hard disk takes over each block once all 512 bytes have arrived.

The core never touches a file. It only marks an image as changed, and the frontend's `Disks` decides what happens next.

```mermaid
flowchart TD
    write[The program writes to a disk] --> mark[The image is marked as changed]
    mark --> policy{What did the user choose?}
    policy -- Save --> idle[Wait until the disk is idle]
    idle --> file[Replace the file]
    policy -- Ask --> leave{Is the disk about to go away?}
    leave -- No --> button[Show the save button]
    leave -- Yes --> question[Ask the user]
    question -- Save --> file
    question -- Do not save --> discard[Forget the changes]
    question -- Cancel --> stay[The disk stays in the drive]
```

A disk goes away when it is ejected or replaced, when another machine starts, and when the window is closed. Protected disks do not appear in the diagram, because the program cannot write to them in the first place. This includes files that the system marks as read-only.

The new contents are written to a second file, which then takes the place of the first. A crash or a full disk can therefore not leave half an image behind.

Undoing an experiment restores the machine but not its disks. What was written may already be in a file, and the two would no longer agree.

## From the launcher to the emulator

The program opens with the launcher, which edits a `Profile`. A profile is plain data and can be saved. `Launch` joins it with the ROM folder and answers two questions: what is still missing, and what the finished machine is. The first is asked after every change, so the Start button is available exactly when starting makes sense. Files are read only when the machine is built, and a file that turns out to be unusable leaves the user in the launcher with an explanation.

```mermaid
flowchart TD
    open[Program opens] --> named{Files on the command line?}
    named -- Yes --> guess[Make a profile from the files]
    guess --> check
    named -- No --> launcher[Launcher shows the profile]
    launcher --> change[User changes a setting or picks a saved profile]
    change --> check{Launch finds a problem?}
    check -- Yes --> explain[Say what is missing]
    explain --> launcher
    check -- No --> ready[Start is available]
    ready --> build[Read the files and build the Emulator]
    build --> usable{All files usable?}
    usable -- No --> explain
    usable -- Yes --> fade[Launcher fades out over the running machine]
    fade --> emulator[Emulator view]
    emulator -- F2 --> pause[Pause the machine]
    pause --> launcher
    launcher -- Back to the machine --> emulator
```

The machine behind the launcher is kept until another one starts, so a look at the settings costs nothing.

## Debugging and stepping

The debugger is part of the core. `Machine::step` executes one instruction and moves the devices forward by its cycles, exactly as `run_frame` does, so stepping does not change the timing. `Debugger` holds the breakpoints and at most one goal, such as the return from a subroutine. `run_frame` asks it before every instruction whether to stop.

Stepping over a subroutine therefore needs no loop of its own. The frontend sets the goal and lets the machine run in the usual way, and the window stays usable even if the subroutine takes a minute.

```mermaid
flowchart TD
    paused[Machine paused] --> action{User's choice}
    action -- Step into --> one[Machine executes one instruction]
    one --> show[Refresh picture, registers, listing and memory]
    show --> paused
    action -- Step over --> call{Is it a JSR?}
    call -- No --> one
    call -- Yes --> goal[Set the goal: back behind the JSR]
    action -- Step out --> leave[Set the goal: subroutine left]
    action -- Run --> run
    goal --> run[Run frames as usual]
    leave --> run
    run --> stop{Breakpoint or goal reached?}
    stop -- No --> next[Execute the next instruction]
    next --> fault{Fault?}
    fault -- No --> run
    fault -- Yes --> faulted[Stop and explain the fault]
    stop -- Yes --> show
    action -- Load a program --> assemble[Assemble the source]
    assemble --> valid{Any mistake?}
    valid -- Yes --> line[Name the line and the mistake]
    line --> paused
    valid -- No --> snapshot[Keep a copy of the machine for Undo]
    snapshot --> write[Write the bytes into memory]
    write --> paused
```

Looking at memory must not disturb the machine, because reading some addresses has effects. `SystemBus::peek` returns what the processor would see without causing them, and all tools use it. `Machine` can be cloned, which is how the assembly workspace goes back to the state before an experiment.

While the machine runs, the open panel is refreshed ten times a second. `CodeView` keeps the listing still as long as the program counter stays inside it, and `MemoryView` remembers the bytes it showed last, so that it can mark those that changed.

## The user interface

The interface is written in Slint and has three layers. The rule between them is that each layer knows only the one below.

```mermaid
flowchart TD
    subgraph shell [Shell of the platform]
        fluent[Fluent: Launcher, CommandBar, Display, StatusBar, ToolsDrawer]
        m3e[Material 3 Expressive, future]
        glass[Liquid Glass, future]
    end
    subgraph contract [Contract in ui/state]
        machine[MachineState]
        launcher[LauncherState]
        tools[ToolsState]
    end
    subgraph logic [Rust view models]
        session[Session]
        launchlogic[Launcher and Profile]
        toollogic[Tools, CodeView and MemoryView]
    end
    fluent --> contract
    m3e -.-> contract
    glass -.-> contract
    session <--> machine
    launchlogic <--> launcher
    toollogic <--> tools
    logic --> core[rustapple-core]
```

The contract consists of Slint globals. They hold the data to show and the callbacks for what the user can do, in terms of the emulator: which disk is in a drive, which registers have changed, start this profile. They contain no colour, size or position. The Rust side fills in the data and answers the callbacks, and never touches a visible element. A test makes sure that the contract does not import anything from a shell (REQ-UI-019).

The shell decides everything about appearance: which controls exist, where they are, and how one view turns into another. The state that belongs only to the appearance, such as whether the information panel is open, stays in the shell.

`Display` works in device pixels and scales without smoothing. By default it uses the largest 4:3 picture that fits. With whole-number scaling it uses the largest whole multiple of the framebuffer, whose lines are always drawn twice as high as its dots are wide.

Typing belongs to the emulated machine. The command bar and the buttons of the tools never take the keyboard focus. Text fields do, and a click on the display gives it back. Shortcuts are function keys, because every letter with Control means something to the machine.

## Design languages

The interface should feel at home on each platform, and the platforms disagree about what that means. One neutral look would be foreign everywhere. The project therefore plans one shell for each of three design languages, all on the same contract (REQ-UI-019).

Desktop systems use Fluent. This shell exists and serves Linux, Windows and macOS. Surfaces lie in quiet layers separated by small steps in brightness and hairlines, controls are compact because a mouse is precise, and colour is reserved for the accent and the state. The accent and the light or dark appearance follow the user's desktop. `Theme` holds these decisions as tokens, and no component contains colours of its own except for lights that imitate hardware.

Android will use Material 3 Expressive. The launcher becomes a list of large cards with a prominent start button, profiles move to the first screen, and the developer tools open as a sheet from the bottom. Colours come from the user's wallpaper through the system's dynamic colour, shapes are rounder, and movement uses springs instead of fixed durations. Touch targets are at least 48 units high.

iOS will use Liquid Glass. Controls float over the picture on translucent material and make room when they are not needed, so the display fills the screen. The launcher becomes a navigation stack with grouped lists, and the tools appear in a sheet that can rest at half height. Slint cannot sample what lies behind a surface the way the system does, so the first version will approximate the material with tinted translucent layers. If that is not convincing, the bars can be native views above the Slint surface, which the contract allows because it does not care who draws.

All shells keep what makes the emulator itself: the logo, the sharp picture, the words used for actions and errors, and the behaviour behind them.

## Adding mobile frontends

A `rustapple-mobile` crate will sit beside the desktop crate and depend on the same core. It will supply its own `InputSource`, fed by an on-screen keyboard and touch controls, and its own `AudioOutput`. It will use the platform's document picker, and it must pause the machine when the system sends the application to the background. None of this requires a change in the core (REQ-PLAT-003).

Three things will move out of the desktop crate when the mobile crate is started: the contract in `ui/state`, the Rust code that fills it, and the conversion of a `FrameBuffer` to a Slint image. They will form a crate that both frontends use, while each keeps its shell, its file dialogs and its sound output. The split is prepared, since the contract already stands alone. Creating the crate before it has a second user would mean guessing at details such as how a mobile system stores the files it has been given.

Slint supports Android through an activity backend and iOS through its winit backend. Both start the program differently from a desktop system, so the entry point stays in the frontend crate.

## Errors

The core returns typed errors and does not log or panic on bad input. The frontend decides how to tell the user. A processor fault leaves the machine stopped at the faulting instruction, where its state can be inspected, and a reset starts it again.
