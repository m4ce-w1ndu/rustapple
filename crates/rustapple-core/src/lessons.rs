//! Short examples for learning 6502 assembly.
//!
//! Every example can be assembled as it is and ends with RTS. They only use
//! entry points that both Apple's ROMs and the built-in one have.

/// An example with its explanation (REQ-UI-018).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lesson {
    /// A short name for the list.
    pub title: &'static str,
    /// What the example teaches.
    pub explanation: &'static str,
    /// The program.
    pub source: &'static str,
}

/// The examples, from simple to more demanding (REQ-UI-018).
pub const LESSONS: &[Lesson] = &[
    Lesson {
        title: "Load and store",
        explanation: "LDA puts a value into the accumulator, and STA copies it to memory. The \
            address $0400 is the top left corner of the text screen, so the letter appears there. \
            The screen wants letters with the high bit set, which is why $80 is added.",
        source: "\
        .org $0300

        lda #'A'+$80    ; the letter A as the screen stores it
        sta $0400       ; first column of the first row
        rts
",
    },
    Lesson {
        title: "Count with a loop",
        explanation: "X counts from 0 to 9. INX sets the zero flag only when X becomes zero, so \
            CPX compares it with the limit. BNE goes back as long as they are not equal. Watch X \
            and the Z flag while you step.",
        source: "\
        .org $0300

        ldx #0
loop:   txa
        clc
        adc #'0'+$80    ; turn the number into a digit
        sta $0480,x     ; second row, column X
        inx
        cpx #10
        bne loop
        rts
",
    },
    Lesson {
        title: "Print a text",
        explanation: "The routine at $FDED prints the character in A at the cursor. The text ends \
            with a zero, and loading that zero sets the zero flag, so BEQ can leave the loop \
            without a comparison.",
        source: "\
COUT = $FDED            ; prints the character in A

        .org $0300

        ldx #0
next:   lda text,x
        beq done
        jsr COUT
        inx
        bne next        ; always, X does not reach zero again
done:   rts

text:   .apple \"HELLO FROM THE 6502\"
        .byte $8D, 0    ; end of the line, end of the text
",
    },
    Lesson {
        title: "Add large numbers",
        explanation: "The processor adds 8 bits at a time. For more, add the low bytes first. ADC \
            leaves the carry behind, and the next ADC includes it in the high bytes. CLC makes \
            sure that nothing is carried into the first addition.",
        source: "\
PRBYTE = $FDDA          ; prints A as two hexadecimal digits

first  = 1000
second = 2345
sum    = $06            ; two bytes in page zero

        .org $0300

        clc
        lda #<first
        adc #<second
        sta sum
        lda #>first
        adc #>second    ; includes the carry
        sta sum+1
        jsr PRBYTE      ; prints 0D11, which is 3345
        lda sum
        jmp PRBYTE      ; its RTS returns for us
",
    },
    Lesson {
        title: "Follow a pointer",
        explanation: "An address in page zero can serve as a pointer. The form (ptr),Y reads the \
            pointer and adds Y. Here it walks through a whole page of the hi-res screen, and INC \
            moves on to the next page. Choose the memory explorer at $2000 to watch it work.",
        source: "\
ptr = $06               ; two bytes in page zero

        .org $0300

        lda #$00
        sta ptr
        lda #$20
        sta ptr+1       ; ptr is now $2000

        lda #$2A        ; every second pixel makes a colour
        ldy #0
fill:   sta (ptr),y
        iny
        bne fill
        inc ptr+1       ; next page
        ldx ptr+1
        cpx #$40        ; one past the hi-res screen
        bne fill

        lda $C057       ; hi-res
        lda $C054       ; page one
        lda $C052       ; full screen
        lda $C050       ; graphics on
        rts
",
    },
    Lesson {
        title: "Make a sound",
        explanation: "Any access to $C030 moves the speaker cone once. Doing it at a steady pace \
            makes a tone. The inner loop with Y sets the pitch and the outer loop with X the \
            length. Change the 120 and listen.",
        source: "\
SPEAKER = $C030

        .org $0300

        ldx #200        ; number of clicks
tone:   lda SPEAKER     ; the value does not matter
        ldy #120        ; larger is lower
wait:   dey
        bne wait
        dex
        bne tone
        rts
",
    },
    Lesson {
        title: "Use the stack",
        explanation: "JSR puts the return address on the stack, and PHA puts A on top of it. What \
            goes on last comes off first. This routine prints a number in binary. It keeps A on \
            the stack while the print routine uses the register for something else.",
        source: "\
COUT = $FDED

        .org $0300

        lda #%10110010
        jsr binary
        rts

binary: ldx #8          ; eight bits
bit:    asl a           ; the top bit goes to the carry
        pha
        lda #0
        adc #'0'+$80    ; adds the carry: a zero or a one
        jsr COUT
        pla
        dex
        bne bit
        rts
",
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assembler::assemble;
    use crate::banking::Bank;
    use crate::builtin::builtin_rom;
    use crate::cpu::CpuVariant;
    use crate::machine::{Machine, MachineConfig};
    use crate::rom::Model;

    /// Runs an example on the built-in ROM until it returns, and gives back the
    /// machine (REQ-MAINT-002).
    fn run(title: &str) -> Machine {
        let lesson = LESSONS.iter().find(|lesson| lesson.title == title);
        let program = assemble(CpuVariant::Nmos6502, lesson.unwrap().source).unwrap();
        let mut machine = Machine::new(MachineConfig::default(), builtin_rom(Model::AppleIIPlus));
        // Get past the start screen to the prompt. The ROM ignores keys that
        // were pressed before it was ready.
        for step in 0..300_000 {
            if step == 100_000 {
                machine.bus.keyboard.press(b' ');
            }
            machine.step().unwrap();
        }
        for segment in &program.segments {
            for (address, byte) in (segment.address..).zip(&segment.bytes) {
                assert!(machine.bus.poke(address, *byte));
            }
        }
        machine.call(program.start().unwrap());
        // The routine is done when the stack is back where it was.
        let sp = machine.cpu.sp;
        for _ in 0..200_000 {
            machine.step().unwrap();
            if machine.cpu.sp > sp {
                return machine;
            }
        }
        panic!("{title} does not return");
    }

    /// Returns the screen as text with one line per row (REQ-MAINT-002).
    fn screen(machine: &Machine) -> String {
        (0..24)
            .flat_map(|row| {
                let start = 0x0400 + row % 8 * 0x80 + row / 8 * 40;
                (start..start + 40).chain([0])
            })
            .map(|address| match address {
                0 => '\n',
                _ => char::from(machine.bus.memory.read(Bank::Main, address) & 0x7F),
            })
            .collect()
    }

    /// Checks that every example returns and does what it says (REQ-UI-018).
    #[test]
    fn examples_work() {
        assert!(screen(&run("Load and store")).starts_with('A'));
        assert!(screen(&run("Count with a loop")).contains("\n0123456789"));
        assert!(screen(&run("Print a text")).contains("HELLO FROM THE 6502"));
        assert!(screen(&run("Add large numbers")).contains("0D11"));
        let machine = run("Follow a pointer");
        assert_eq!(machine.bus.peek(0x3FFF), 0x2A);
        assert!(machine.bus.display.hires && !machine.bus.display.text);
        run("Make a sound");
        assert!(screen(&run("Use the stack")).contains("10110010"));
        assert_eq!(LESSONS.len(), 7, "a new example needs a check here");
    }
}
