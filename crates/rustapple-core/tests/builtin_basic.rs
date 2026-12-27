//! Types programs into the built-in BASIC and reads the screen.

use rustapple_core::banking::Bank;
use rustapple_core::builtin::builtin_rom;
use rustapple_core::host::{AudioOutput, InputSource, InputState, VideoOutput};
use rustapple_core::machine::{Machine, MachineConfig};
use rustapple_core::rom::Model;
use rustapple_core::video::FrameBuffer;

/// A host without a keyboard, screen or speaker.
struct NoHost;

impl InputSource for NoHost {
    /// Presses nothing (REQ-MAINT-002).
    fn poll(&mut self) -> InputState {
        InputState::default()
    }
}

impl VideoOutput for NoHost {
    /// Ignores the picture (REQ-MAINT-002).
    fn present(&mut self, _frame: &FrameBuffer) {}
}

impl AudioOutput for NoHost {
    /// Ignores the sound (REQ-MAINT-002).
    fn queue_samples(&mut self, _samples: &[f32]) {}
}

/// Runs the machine for some frames (REQ-MAINT-002).
fn run(machine: &mut Machine, frames: u32) {
    for _ in 0..frames {
        machine
            .run_frame(&mut NoHost, &mut NoHost, &mut NoHost)
            .unwrap();
    }
}

/// Types text as soon as the machine takes each key (REQ-MAINT-002).
fn type_text(machine: &mut Machine, text: &str) {
    for key in text.replace('\n', "\r").bytes() {
        machine.bus.keyboard.press(key);
        for _ in 0..300 {
            if machine.bus.keyboard.read() & 0x80 == 0 {
                break;
            }
            run(machine, 1);
        }
        assert_eq!(machine.bus.keyboard.read() & 0x80, 0, "no answer to a key");
    }
}

/// Starts a machine and waits for the prompt (REQ-MAINT-002).
fn start(model: Model) -> Machine {
    let mut machine = Machine::new(MachineConfig::default(), builtin_rom(model));
    run(&mut machine, 20);
    // Any key ends the start screen.
    machine.bus.keyboard.press(b' ');
    run(&mut machine, 20);
    machine
}

/// Returns the rows of the text screen (REQ-MAINT-002).
fn screen(machine: &Machine) -> Vec<String> {
    (0..24)
        .map(|row| {
            let start = 0x0400 + row % 8 * 0x80 + row / 8 * 40;
            let row: String = (start..start + 40)
                .map(|address| machine.bus.memory.read(Bank::Main, address))
                .map(|code| {
                    if code == 0x20 {
                        '#'
                    } else {
                        char::from(code & 0x7F)
                    }
                })
                .collect();
            row.trim_end().to_owned()
        })
        .collect()
}

/// Types lines on a fresh machine and returns what was printed after the last
/// of them (REQ-MAINT-002).
fn answer(lines: &str) -> Vec<String> {
    let mut machine = start(Model::AppleIIPlus);
    type_text(&mut machine, "HOME\n");
    type_text(&mut machine, lines);
    run(&mut machine, 60);
    let rows = screen(&machine);
    let last = lines.trim_end().lines().last().unwrap();
    let echo = rows
        .iter()
        .rposition(|row| row == &format!("II>{last}"))
        .unwrap_or_else(|| panic!("the command is gone:\n{}", rows.join("\n")));
    rows[echo + 1..]
        .iter()
        .take_while(|row| *row != "II>`")
        .cloned()
        .collect()
}

/// Checks that the machine shows the logo in hi-res first and as text blocks
/// above the prompt later (REQ-CORE-017, REQ-VIDEO-006).
#[test]
fn logo_is_shown_twice() {
    let mut machine = Machine::new(MachineConfig::default(), builtin_rom(Model::AppleIIPlus));
    run(&mut machine, 40);
    assert!(machine.bus.display.hires && !machine.bus.display.text);
    let lit = (0x2000..0x4000)
        .filter(|address| machine.bus.memory.read(Bank::Main, *address) & 0x7F != 0)
        .count();
    assert!(lit > 1_000, "{lit} bytes are lit");
    assert_eq!(screen(&machine)[21].trim(), "RUSTAPPLE II");

    run(&mut machine, 120);
    assert!(machine.bus.display.text);
    let rows = screen(&machine);
    assert_eq!(rows[4], "  ###    #    ###");
    assert_eq!(rows[5].trim_start_matches(['#', ' ']), "RUSTAPPLE II");
    assert_eq!(rows[13], "46847 BYTES FREE. TYPE HELP FOR A LIST");
    assert_eq!(rows[16], "II>`");
}

/// Checks operators, precedence and number formats (REQ-CORE-017).
#[test]
fn expressions() {
    for (expression, expected) in [
        ("2+3*4", "14"),
        ("(2+3)*4", "20"),
        ("-7/2", "-3"),
        ("-7 MOD 3", "-1"),
        ("10-4-3", "3"),
        ("$FF+1", "256"),
        ("3<4 AND 2<>2", "0"),
        ("NOT 1=2", "1"),
        ("-5<3", "1"),
        ("ABS(-9);\" \";SGN(-9)", "9 -1"),
        ("HEX$(4660);CHR$(33)", "1234!"),
        ("1,2", "1       2"),
        ("300*100", "30000"),
        ("32767", "32767"),
    ] {
        assert_eq!(
            answer(&format!("PRINT {expression}\n")),
            [expected],
            "{expression}"
        );
    }
}

/// Checks loops, subroutines, conditions and jumps (REQ-CORE-017).
#[test]
fn programs_run() {
    let program = "\
10 FOR I=1 TO 3
20 GOSUB 100
30 NEXT I
40 FOR J=5 TO 1 STEP -2:PRINT J;:NEXT
50 IF I=4 THEN 70
60 PRINT \"WRONG\"
70 PRINT:END
100 IF I<>2 THEN PRINT I*I;\" \";
110 RETURN
RUN
";
    assert_eq!(answer(program), ["1 9 531"]);
}

/// Checks that lines are sorted, replaced, removed and listed as typed
/// (REQ-CORE-017).
#[test]
fn lines_are_edited() {
    let program = "\
30 print \"Mixed\"
10 REM Keep to this
20 X=1
20 X = X+PEEK(49152)
15 HOME
15
LIST
";
    assert_eq!(
        answer(program),
        // The II Plus shows capitals only, but the text is stored as typed.
        [
            "10 REM KEEP TO THIS",
            "20 X = X+PEEK(49152)",
            "30 PRINT \"MIXED\""
        ]
    );
}

/// Checks that mistakes are explained and name the line (REQ-CORE-017).
#[test]
fn mistakes_are_explained() {
    for (lines, expected) in [
        ("PRINT 1/0\n", "OOPS: DIVISION BY ZERO"),
        ("PRONT 1\n", "OOPS: NOT UNDERSTOOD"),
        ("PRINT 99999\n", "OOPS: NUMBER TOO BIG"),
        ("10 GOTO 50\nRUN\n", "OOPS: NO SUCH LINE IN LINE 10"),
        ("10 NEXT\nRUN\n", "OOPS: NEXT HAS NO FOR IN LINE 10"),
        ("10 GOSUB 10\nRUN\n", "OOPS: NESTED TOO DEEPLY IN LINE 10"),
        ("BOOT 5\n", "OOPS: SLOT CANNOT START"),
    ] {
        assert_eq!(answer(lines), [expected]);
    }
    // Forty opening parentheses must not overrun the processor's stack.
    let deep = format!("PRINT {}1\n", "(".repeat(100));
    let mut machine = start(Model::AppleIIPlus);
    type_text(&mut machine, &deep);
    // Looking for keywords takes a while in such a long line.
    run(&mut machine, 90);
    assert!(screen(&machine).contains(&"OOPS: NESTED TOO DEEPLY".to_owned()));
}

/// Checks INPUT, and that Control+C stops a program that never ends
/// (REQ-CORE-017).
#[test]
fn input_and_interruption() {
    let mut machine = start(Model::AppleIIPlus);
    type_text(
        &mut machine,
        "HOME\n10 INPUT \"AGE\";A\n20 PRINT A+1\n30 GOTO 30\nRUN\n41\n",
    );
    run(&mut machine, 10);
    type_text(&mut machine, "\u{3}");
    run(&mut machine, 20);
    let rows = screen(&machine);
    assert_eq!(
        rows[3..8],
        ["II>RUN", "AGE? 41", "42", "STOPPED IN LINE 30", "II>`"]
    );
}

/// Checks lo-res graphics, POKE and calls to machine code (REQ-CORE-017).
#[test]
fn graphics_and_machine_code() {
    let mut machine = start(Model::AppleIIe);
    type_text(
        &mut machine,
        "gr:color=9:plot 3,5:color=2:plot 3,4\npoke 768,169:poke 769,65:poke 770,32\n\
         poke 771,237:poke 772,253:poke 773,96:call 768:print \"b\"\n",
    );
    run(&mut machine, 30);
    assert!(!machine.bus.display.text && machine.bus.display.mixed);
    // Rows 4 and 5 share a byte, with the upper one in the low half.
    assert_eq!(machine.bus.memory.read(Bank::Main, 0x0503), 0x92);
    let rows = screen(&machine);
    assert!(rows.contains(&"Ab".to_owned()), "{}", rows.join("\n"));
}

/// Checks that a reset keeps the program and that a BRK returns to the prompt
/// (REQ-CORE-003, REQ-CORE-017).
#[test]
fn reset_and_break_keep_the_program() {
    let mut machine = start(Model::AppleIIPlus);
    type_text(&mut machine, "10 PRINT 77\nPOKE 768,0:CALL 768\n");
    run(&mut machine, 20);
    assert!(screen(&machine).contains(&"BRK AT $0300".to_owned()));
    machine.reset();
    run(&mut machine, 20);
    type_text(&mut machine, "RUN\n");
    run(&mut machine, 20);
    assert!(screen(&machine).contains(&"77".to_owned()));
}

/// Checks the list of words and that the screen scrolls (REQ-CORE-017).
#[test]
fn help_lists_the_words() {
    let rows = answer("HELP\n");
    let words: Vec<_> = rows.iter().flat_map(|row| row.split(' ')).collect();
    assert_eq!(words.first(), Some(&"PRINT"));
    assert!(words.contains(&"HEX$"));

    let mut machine = start(Model::AppleIIPlus);
    type_text(&mut machine, "10 FOR I=1 TO 40:PRINT I:NEXT\nRUN\n");
    run(&mut machine, 120);
    let rows = screen(&machine);
    assert_eq!(rows[21..], ["39", "40", "II>`"]);
}
