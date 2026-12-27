; RustApple BASIC, a small integer BASIC written for this project.
; (REQ-CORE-017)
;
; Lines are stored with their keywords replaced by one byte tokens. A stored
; line is its length, its number in two bytes, the text and a zero. A length of
; zero marks the end of the program.
;
; The interpreter keeps nothing on the processor's stack between statements.
; Every statement ends with a jump to `next`, and an error can simply jump to
; `prompt`, which empties the stack.

; ---- Page zero ----

VAL     = $40           ; the result of the last expression, two bytes each
LEFT    = $42           ; the left side of an operator
RES     = $44
NUM     = $46           ; a line number
PTR     = $48           ; a line in the program
PROGEND = $4A           ; the zero at the end of the program
SAVE    = $4C
SEED    = $4E           ; random numbers
; The next nine bytes are copied to the loop stack as one block.
LOOPVAR = $50           ; offset of the loop variable
LIMIT   = $51
STEP    = $53
TXT     = $55           ; the next character to interpret
LINE    = $57           ; the current program line
; ----
RUNNING = $59           ; zero while a typed command is carried out
LOOPS   = $5A           ; bytes used on the loop stack
CALLS   = $5B           ; bytes used on the subroutine stack
SIGN    = $5C
SIGN2   = $5D
KEYWORD = $5E           ; pointer into the keyword table
TOKEN   = $60
START   = $61
LENGTH  = $62
VARS    = $80           ; A to Z, two bytes each

; ---- Other memory ----

INBUF   = $0200         ; the typed line
LOOPSTK = $0280         ; 8 entries of 9 bytes
CALLSTK = $02C8         ; 13 entries of 4 bytes
PROG    = $0800         ; the program
MEMTOP  = $BF           ; page after the last one for programs

; ---- Prompt and line editing ----

; Clears the program and the variables and prints how much memory is free.
basicinit:
        jsr clrprog
        lda #<$BF00-PROG-1
        sta VAL
        lda #>$BF00-PROG-1
        sta VAL+1
        jsr printu
        lda #<msgfree
        ldy #>msgfree
        jmp puts

; Reads a command and carries it out. Also the place to return to from machine
; code that has lost its way.
warm:   cld
prompt: ldx #$FF
        txs
        lda #0
        sta RUNNING
        lda CH
        beq ready
        jsr crlf
ready:  lda #<msgprompt
        ldy #>msgprompt
        jsr puts
        jsr getline
        jsr tokenise
        lda #<INBUF
        sta TXT
        lda #>INBUF
        sta TXT+1
        jsr peekc
        beq ready
        jsr isdigit
        bcc edit
        jmp stmt

; Handles a line that starts with a number: replaces, adds or removes it.
edit:   jsr number
        lda VAL
        sta NUM
        lda VAL+1
        sta NUM+1
        jsr peekc       ; skips the spaces after the number
        jsr findline
        bcc @absent
        jsr delete
@absent:
        ldy #0
@measure:
        lda (TXT),y
        beq @measured
        iny
        bne @measure
@measured:
        tya
        beq @done       ; only a number: the line is gone
        clc
        adc #4
        sta LENGTH
        jsr makeroom
        ldy #0
        lda LENGTH
        sta (PTR),y
        iny
        lda NUM
        sta (PTR),y
        iny
        lda NUM+1
        sta (PTR),y
        ; Copy the text and its zero. PTR moves on so that Y fits both.
        lda PTR
        clc
        adc #3
        sta PTR
        bcc @same
        inc PTR+1
@same:  ldy #0
@copy:  lda (TXT),y
        sta (PTR),y
        beq @done
        iny
        bne @copy
@done:  jsr clrstk
        jmp ready

; Finds the line NUM. Returns with the carry set and PTR at the line, or with
; the carry clear and PTR where such a line belongs.
findline:
        lda #<PROG
        sta PTR
        lda #>PROG
        sta PTR+1
@test:  ldy #0
        lda (PTR),y
        beq @no
        ldy #2
        lda (PTR),y
        cmp NUM+1
        bcc @next
        bne @no
        dey
        lda (PTR),y
        cmp NUM
        bcc @next
        bne @no
        rts             ; the comparison has set the carry
@next:  jsr nextptr
        jmp @test
@no:    clc
        rts

; Moves PTR to the next line.
nextptr:
        ldy #0
        lda (PTR),y
        clc
        adc PTR
        sta PTR
        bcc @same
        inc PTR+1
@same:  rts

; Removes the line at PTR by moving everything after it down.
delete: lda PTR
        sta DST
        lda PTR+1
        sta DST+1
        ldy #0
        lda (PTR),y
        clc
        adc PTR
        sta SRC
        lda PTR+1
        adc #0
        sta SRC+1
@copy:  lda (SRC),y
        sta (DST),y
        lda SRC
        cmp PROGEND
        bne @more
        lda SRC+1
        cmp PROGEND+1
        beq @end
@more:  inc SRC
        bne @dst
        inc SRC+1
@dst:   inc DST
        bne @copy
        inc DST+1
        bne @copy       ; always
@end:   lda DST
        sta PROGEND
        lda DST+1
        sta PROGEND+1
        rts

; Moves everything from PTR on up by LENGTH bytes, starting at the end.
makeroom:
        lda PROGEND
        sta SRC
        clc
        adc LENGTH
        sta DST
        lda PROGEND+1
        sta SRC+1
        adc #0
        sta DST+1
        cmp #MEMTOP
        bcc @fits
        lda #<errfull
        ldy #>errfull
        jmp fail
@fits:  lda DST
        sta PROGEND
        lda DST+1
        sta PROGEND+1
        ldy #0
@copy:  lda (SRC),y
        sta (DST),y
        lda SRC
        cmp PTR
        bne @more
        lda SRC+1
        cmp PTR+1
        beq @end
@more:  lda SRC
        bne @src
        dec SRC+1
@src:   dec SRC
        lda DST
        bne @dst
        dec DST+1
@dst:   dec DST
        jmp @copy
@end:   rts

; Forgets the program, the variables and the stacks.
clrprog:
        lda #<PROG
        sta PROGEND
        lda #>PROG
        sta PROGEND+1
        lda #0
        sta PROG
clrvars:
        ldx #51
        lda #0
@loop:  sta VARS,x
        dex
        bpl @loop
clrstk: lda #0
        sta LOOPS
        sta CALLS
        rts

; Reads a line into INBUF and ends it with a zero.
getline:
        ldx #0
@key:   jsr getkey
        cmp #$0D
        beq @end
        cmp #$03        ; Control+C
        bne @edit
        jmp stopped
@edit:  cmp #$08
        beq @back
        cmp #$7F
        beq @back
        cmp #' '
        bcc @key
        cpx #120
        bcs @key
        sta INBUF,x
        inx
        jsr putc
        jmp @key
@back:  cpx #0
        beq @key
        dex
        lda #$08
        jsr putc
        lda #' '
        jsr putc
        lda #$08
        jsr putc
        jmp @key
@end:   lda #0
        sta INBUF,x
        jmp crlf

; ---- Tokens ----

; Replaces the keywords in INBUF by tokens. X is where we read and Y where we
; write, which can never overtake it. Text in quotes stays as it is.
tokenise:
        ldx #0
        ldy #0
@next:  lda INBUF,x
        beq @store
        cmp #'"'
        beq @text
        jsr upper
        cmp #'?'
        bne @word
        lda #T_PRINT
        bne @store      ; always
@word:  jsr match
        bcs @token
        lda INBUF,x
        jsr upper
@store: sta INBUF,y
        inx
        iny
        cmp #0
        bne @next
        rts
@token: sta INBUF,y
        iny
        cmp #T_REM
        bne @next
        ; A remark is kept word for word.
@rest:  lda INBUF,x
        sta INBUF,y
        beq @end
        inx
        iny
        bne @rest       ; always
@text:  sta INBUF,y
        inx
        iny
        lda INBUF,x
        beq @store
        cmp #'"'
        bne @text
        beq @store      ; always
@end:   rts

; Looks for a keyword at INBUF,X. Returns with the carry set, the token in A
; and X behind the word, or with the carry clear and X unchanged. Keeps Y.
match:  stx START
        sty SAVE
        lda #<keywords
        sta KEYWORD
        lda #>keywords
        sta KEYWORD+1
        lda #$80
        sta TOKEN
@word:  ldx START
        ldy #0
        lda (KEYWORD),y
        beq @none
@char:  lda INBUF,x
        jsr upper
        sta TMP
        lda (KEYWORD),y
        and #$7F
        cmp TMP
        bne @skip
        inx
        lda (KEYWORD),y
        bmi @found      ; bit 7 marks the last letter
        iny
        bne @char       ; always
@skip:  jsr skipword
        inc TOKEN
        bne @word       ; always
@found: lda TOKEN
        ldy SAVE
        sec
        rts
@none:  ldy SAVE
        clc
        rts

; Moves KEYWORD past the word that Y is in.
skipword:
        lda (KEYWORD),y
        iny
        cmp #$80
        bcc skipword
        tya
        clc
        adc KEYWORD
        sta KEYWORD
        bcc @same
        inc KEYWORD+1
@same:  rts

; Prints the word for the token in A. Keeps nothing.
putword:
        sec
        sbc #$80
        tax
        lda #<keywords
        sta KEYWORD
        lda #>keywords
        sta KEYWORD+1
        ldy #0
@count: dex
        bmi @print
        jsr skipword
        ldy #0
        beq @count      ; always
@print: lda (KEYWORD),y
        jsr putc
        asl a
        iny
        bcc @print
        rts

; Turns a lowercase letter in A into a capital.
upper:  cmp #'a'
        bcc @done
        cmp #'z'+1
        bcs @done
        and #$DF
@done:  rts

; ---- Reading the program text ----

; Returns the next character that is not a space. The zero flag is set at the
; end of the line. Keeps X.
peekc:  ldy #0
        lda (TXT),y
        cmp #' '
        bne @done
        jsr advance
        jmp peekc
@done:  cmp #0
        rts

; Moves past one character. Keeps all registers.
advance:
        inc TXT
        bne @same
        inc TXT+1
@same:  rts

; Clears the carry if A is a digit.
isdigit:
        cmp #'0'
        bcc @no
        cmp #'9'+1
        rts
@no:    sec
        rts

; Moves past the character in A, which has to come next.
expect: sta TMP
        jsr peekc
        cmp TMP
        bne syntax
        jmp advance

; Reads the name of a variable and returns its offset in X.
getvar: jsr peekc
        cmp #'A'
        bcc syntax
        cmp #'Z'+1
        bcs syntax
        sbc #'A'-1      ; the carry is clear, so one less
        asl a
        tax
        jmp advance

syntax: lda #<errsyntax
        ldy #>errsyntax
        jmp fail

; Reads a decimal number into VAL.
number: lda #0
        sta VAL
        sta VAL+1
@digit: jsr peekc
        jsr isdigit
        bcs @done
        and #$0F
        pha
        lda VAL+1
        cmp #$1A        ; ten times as much would not fit
        bcs @big
        ldx VAL+1       ; VAL = (VAL * 4 + VAL) * 2
        lda VAL
        asl VAL
        rol VAL+1
        asl VAL
        rol VAL+1
        clc
        adc VAL
        sta VAL
        txa
        adc VAL+1
        sta VAL+1
        asl VAL
        rol VAL+1
        bcs @big
        pla
        clc
        adc VAL
        sta VAL
        bcc @same
        inc VAL+1
        beq @big
@same:  jsr advance
        jmp @digit
@done:  rts
@big:   lda #<errbig
        ldy #>errbig
        jmp fail

; Reads a hexadecimal number into VAL.
hex:    jsr advance
        lda #0
        sta VAL
        sta VAL+1
        sta LENGTH
@digit: ldy #0
        lda (TXT),y
        jsr isdigit
        bcc @value
        cmp #'A'
        bcc @done
        cmp #'F'+1
        bcs @done
        sbc #6          ; one more because of the carry
@value: and #$0F
        ldx #4
@shift: asl VAL
        rol VAL+1
        dex
        bne @shift
        ora VAL
        sta VAL
        inc LENGTH
        jsr advance
        jmp @digit
@done:  lda LENGTH
        bne @near1
        jmp syntax
@near1:
        rts

; ---- Expressions ----

; Evaluates an expression into VAL.
expr:   lda #0
; Evaluates as long as the operators bind more tightly than A says. What is on
; the left of an operator waits on the processor's stack.
eval:   pha
        tsx
        cpx #$30
        bcs @room
        lda #<errdeep
        ldy #>errdeep
        jmp fail
@room:  jsr factor
@loop:  jsr peekc
        sec
        sbc #T_FIRSTOP
        bcc @done
        cmp #OPERATORS
        bcs @done
        tax
        pla
        pha
        cmp strength,x
        bcs @done
        jsr advance
        lda VAL+1
        pha
        lda VAL
        pha
        txa
        pha
        lda strength,x
        jsr eval
        pla
        tax
        pla
        sta LEFT
        pla
        sta LEFT+1
        jsr apply
        jmp @loop
@done:  pla
        rts

; Evaluates a value: a number, a variable, a function or parentheses.
factor: jsr peekc
        jsr isdigit
        bcs @other
        jmp number
@other: cmp #'$'
        bne @paren
        jmp hex
@paren: cmp #'('
        bne minusop
inparen:
        lda #'('
        jsr expect
        jsr expr
        lda #')'
        jmp expect
minusop:
        cmp #T_MINUS
        bne @plus
        jsr advance
        jsr factor
        jmp negate
@plus:  cmp #T_PLUS
        bne @not
        jsr advance
        jmp factor
@not:   cmp #T_NOT
        bne function
        jsr advance
        lda #2          ; comparisons are part of what is negated
        jsr eval
        lda VAL
        ora VAL+1
        beq true
false:  lda #0
        beq setbyte     ; always
function:
        cmp #T_ABS
        bcs @call
        jsr getvar
        lda VARS,x
        sta VAL
        lda VARS+1,x
        sta VAL+1
        rts
@call:  cmp #T_KEY
        beq @key
        bcs @bad        ; CHR$ and HEX$ only make sense in PRINT
        pha
        jsr advance
        jsr inparen
        pla
        cmp #T_ABS
        beq abs
        cmp #T_PEEK
        beq peek
        cmp #T_SGN
        beq sgn
        jmp rnd
@key:   jsr advance
        lda KEY
        bpl false
        sta STROBE
        and #$7F
        jmp setbyte
@bad:   jmp syntax

true:   lda #1
; Sets VAL to the byte in A.
setbyte:
        sta VAL
        lda #0
        sta VAL+1
        rts

peek:   ldy #0
        lda (VAL),y
        jmp setbyte

abs:    lda VAL+1
        bpl isabs
negate: sec
        lda #0
        sbc VAL
        sta VAL
        lda #0
        sbc VAL+1
        sta VAL+1
isabs:  rts

sgn:    lda VAL+1
        bmi @minus
        ora VAL
        bne true
        rts
@minus: lda #$FF
        sta VAL
        sta VAL+1
        rts

; Returns a random number from 0 up to but not including VAL.
rnd:    lda VAL+1
        bmi @bad
        ora VAL
        beq @bad
        lda VAL
        pha
        lda VAL+1
        pha
        ; The next number is the last one times 25173 plus 13849.
        lda SEED
        sta LEFT
        lda SEED+1
        sta LEFT+1
        lda #<25173
        sta VAL
        lda #>25173
        sta VAL+1
        jsr times
        clc
        lda VAL
        adc #<13849
        sta SEED
        lda VAL+1
        adc #>13849
        sta SEED+1
        ; The lowest bit just alternates, so leave it out.
        lsr a
        sta LEFT+1
        lda SEED
        ror a
        sta LEFT
        pla
        sta VAL+1
        pla
        sta VAL
        jmp modulo
@bad:   jmp range

; Combines LEFT and VAL with the operator in X.
apply:  cpx #6
        bcs @arithmetic
        lda wanted,x
        pha
        jsr compare
        sta TMP
        pla
        and TMP
        bne @true
        jmp false
@true:  jmp true
@arithmetic:
        txa
        asl a
        tax
        lda operations-11,x
        pha
        lda operations-12,x
        pha
        rts             ; jumps to the address just pushed, plus one

; How tightly each operator binds, and the results that make a comparison true.
strength:
        .byte 3, 3, 3, 3, 3, 3, 4, 4, 5, 5, 5, 2, 1
wanted: .byte 3, 6, 5, 1, 2, 4
operations:
        .word plus-1, minus-1, times-1, over-1, modulo-1, both-1, either-1

; Compares LEFT with VAL. Returns 1 for less, 2 for equal and 4 for greater.
compare:
        lda LEFT
        cmp VAL
        bne @differ
        lda LEFT+1
        cmp VAL+1
        beq @equal
@differ:
        lda LEFT
        cmp VAL
        lda LEFT+1
        sbc VAL+1
        bvc @valid
        eor #$80        ; an overflow turns the sign around
@valid: bmi @less
        lda #4
        rts
@less:  lda #1
        rts
@equal: lda #2
        rts

plus:   clc
        lda LEFT
        adc VAL
        sta VAL
        lda LEFT+1
        adc VAL+1
        sta VAL+1
        rts

minus:  sec
        lda LEFT
        sbc VAL
        sta VAL
        lda LEFT+1
        sbc VAL+1
        sta VAL+1
        rts

both:   lda LEFT
        and VAL
        sta VAL
        lda LEFT+1
        and VAL+1
        sta VAL+1
        rts

either: lda LEFT
        ora VAL
        sta VAL
        lda LEFT+1
        ora VAL+1
        sta VAL+1
        rts

; Multiplies by adding VAL for every bit set in LEFT, highest first.
times:  lda #0
        sta RES
        sta RES+1
        ldx #16
@bit:   asl RES
        rol RES+1
        asl LEFT
        rol LEFT+1
        bcc @zero
        clc
        lda RES
        adc VAL
        sta RES
        lda RES+1
        adc VAL+1
        sta RES+1
@zero:  dex
        bne @bit
setres: lda RES
        sta VAL
        lda RES+1
        sta VAL+1
        rts

over:   jsr divide
        lda LEFT
        sta VAL
        lda LEFT+1
        sta VAL+1
        lda SIGN
        bmi negres
        rts
modulo: jsr divide
        jsr setres
        lda SIGN2
        bmi negres
        rts
negres: jmp negate

; Divides LEFT by VAL without their signs, the way it is done on paper. The
; result is in LEFT and the remainder in RES. SIGN and SIGN2 say which signs
; they should have.
divide: lda VAL
        ora VAL+1
        beq @zero
        lda LEFT+1
        sta SIGN2
        eor VAL+1
        sta SIGN
        jsr abs
        lda LEFT+1
        bpl @positive
        sec
        lda #0
        sbc LEFT
        sta LEFT
        lda #0
        sbc LEFT+1
        sta LEFT+1
@positive:
        lda #0
        sta RES
        sta RES+1
        ldx #16
@bit:   asl LEFT
        rol LEFT+1
        rol RES
        rol RES+1
        sec
        lda RES
        sbc VAL
        tay
        lda RES+1
        sbc VAL+1
        bcc @small
        sta RES+1
        sty RES
        inc LEFT
@small: dex
        bne @bit
        rts
@zero:  lda #<errzero
        ldy #>errzero
        jmp fail

; ---- Running ----

; Carries out the statement at TXT.
stmt:   lda KEY
        cmp #$83        ; Control+C
        bne @go
        sta STROBE
        jmp stopped
@go:    jsr peekc
        beq eol
        cmp #':'
        beq @colon
        cmp #$80
        bcc @let
        sbc #$80
        cmp #STATEMENTS
        bcs @bad
        asl a
        tax
        jsr advance
        lda handlers+1,x
        pha
        lda handlers,x
        pha
        rts             ; jumps to the handler
@let:   jmp let
@colon: jsr advance
        jmp stmt
@bad:   jmp syntax

; Follows a statement. Only a colon or the end of the line may come now.
next:   jsr peekc
        beq eol
        cmp #':'
        beq stmt
        jmp syntax

; Goes to the next line, or back to the prompt after a typed command.
eol:    lda RUNNING
        beq toprompt
        ldy #0
        lda (LINE),y
        clc
        adc LINE
        sta LINE
        bcc startline
        inc LINE+1
startline:
        ldy #0
        lda (LINE),y
        beq toprompt
        clc
        lda LINE
        adc #3
        sta TXT
        lda LINE+1
        adc #0
        sta TXT+1
        jmp stmt
toprompt:
        jmp prompt

; Prints an error, with the line number if a program is running.
fail:   pha
        tya
        pha
        lda CH
        beq @start
        jsr crlf
@start: lda #<msgoops
        ldy #>msgoops
        jsr puts
        pla
        tay
        pla
        jsr puts
where:  lda RUNNING
        beq @direct
        lda #<msgline
        ldy #>msgline
        jsr puts
        ldy #1
        lda (LINE),y
        sta VAL
        iny
        lda (LINE),y
        sta VAL+1
        jsr printu
@direct:
        jsr crlf
        jmp prompt

range:  lda #<errrange
        ldy #>errrange
        jmp fail

; Handles Control+C and STOP.
stopped:
        lda CH
        beq @start
        jsr crlf
@start: lda #<msgstop
        ldy #>msgstop
        jsr puts
        jmp where

; Handles the BRK instruction. The address on the stack is two past it.
break:  pla
        pla
        sec
        sbc #2
        sta VAL
        pla
        sbc #0
        sta VAL+1
        cld
        jsr crlf
        lda #<msgbreak
        ldy #>msgbreak
        jsr puts
        lda VAL+1
        jsr prbyte
        lda VAL
        jsr prbyte
        jsr crlf
        jmp prompt

; ---- Printing numbers ----

; Prints VAL with its sign.
printn: lda VAL+1
        bpl printu
        lda #'-'
        jsr putc
        jsr negate
; Prints VAL as a number from 0 to 65535.
printu: lda #0
        sta LENGTH      ; stays zero until the first digit is printed
        ldx #8
@place: ldy #0
@count: lda VAL
        cmp powers,x
        lda VAL+1
        sbc powers+1,x
        bcc @digit
        sta VAL+1
        lda VAL
        sbc powers,x    ; the carry is still set
        sta VAL
        iny
        bne @count      ; always
@digit: tya
        bne @print
        cpx #0
        beq @print      ; the last digit is printed even if it is zero
        lda LENGTH
        beq @skip
@print: inc LENGTH
        tya
        ora #'0'
        jsr putc
@skip:  dex
        dex
        bpl @place
        rts

powers: .word 1, 10, 100, 1000, 10000

; ---- Statements ----

let:    jsr getvar
        txa
        pha
        lda #T_EQUAL
        jsr expect
        jsr expr
        pla
        tax
        jsr setvar
        jmp next

; Stores VAL in the variable at offset X.
setvar: lda VAL
        sta VARS,x
        lda VAL+1
        sta VARS+1,x
        rts

print:  jsr peekc
        beq @newline
        cmp #':'
        beq @newline
        cmp #';'
        beq @joined
        cmp #','
        beq @tab
        cmp #'"'
        beq @text
        cmp #T_CHR
        beq @character
        cmp #T_HEX
        beq @hex
        jsr expr
        jsr printn
        jmp print
@tab:   lda #' '
        jsr putc
        lda CH
        and #$07
        bne @tab
@joined:
        jsr advance
        jsr peekc       ; a separator at the end keeps the line open
        beq @end
        cmp #':'
        bne print
@end:   jmp next
@newline:
        jsr crlf
        jmp next
@text:  jsr puttext
        jmp print
@character:
        jsr advance
        jsr inparen
        lda VAL
        jsr putc
        jmp print
@hex:   jsr advance
        jsr inparen
        lda VAL+1
        beq @low
        jsr prbyte
@low:   lda VAL
        jsr prbyte
        jmp print

; Prints the quoted text at TXT.
puttext:
        jsr advance
        ldy #0
        lda (TXT),y
        beq @end        ; the closing quote is missing
        cmp #'"'
        beq @close
        jsr putc
        jmp puttext
@close: jsr advance
@end:   rts

input:  lda RUNNING
        bne @allowed
        ; Typing the answer would overwrite the command itself.
        lda #<errdirect
        ldy #>errdirect
        jmp fail
@allowed:
        jsr peekc
        cmp #'"'
        bne @variable
        jsr puttext
        lda #';'
        jsr expect
@variable:
        jsr getvar
        stx LOOPVAR
        lda TXT
        pha
        lda TXT+1
        pha
@ask:   lda #'?'
        jsr putc
        lda #' '
        jsr putc
        jsr getline
        jsr tokenise
        lda #<INBUF
        sta TXT
        lda #>INBUF
        sta TXT+1
        jsr peekc
        beq @ask
        jsr expr
        ldx LOOPVAR
        jsr setvar
        pla
        sta TXT+1
        pla
        sta TXT
        jsr peekc
        cmp #','
        bne @end
        jsr advance
        jmp @variable
@end:   jmp next

if:     jsr expr
        lda VAL
        ora VAL+1
        beq @no
        jsr peekc
        cmp #T_THEN
        bne @go
        jsr advance
        jsr peekc
        jsr isdigit
        bcc goto        ; THEN 100 means THEN GOTO 100
@go:    jmp stmt
@no:    jmp eol         ; the rest of the line belongs to the condition

goto:   jsr expr
jump:   lda VAL
        sta NUM
        lda VAL+1
        sta NUM+1
        jsr findline
        bcs @found
        lda #<errline
        ldy #>errline
        jmp fail
@found: lda PTR
        sta LINE
        lda PTR+1
        sta LINE+1
        lda #1
        sta RUNNING
        jmp startline

gosub:  lda RUNNING
        bne @allowed
        lda #<errdirect
        ldy #>errdirect
        jmp fail
@allowed:
        jsr expr
        ldx CALLS
        cpx #52
        bcs toodeep
        ldy #0
@push:  lda TXT,y       ; TXT and LINE are neighbours
        sta CALLSTK,x
        inx
        iny
        cpy #4
        bne @push
        stx CALLS
        jmp jump
toodeep:
        lda #<errdeep
        ldy #>errdeep
        jmp fail

return: ldx CALLS
        bne @some
        lda #<errreturn
        ldy #>errreturn
        jmp fail
@some:  ldy #3
@pull:  dex
        lda CALLSTK,x
        sta TXT,y
        dey
        bpl @pull
        stx CALLS
        jmp next

for:    jsr getvar
        stx LOOPVAR
        lda #T_EQUAL
        jsr expect
        jsr expr
        ldx LOOPVAR
        jsr setvar
        lda #T_TO
        jsr expect
        jsr expr
        lda VAL
        sta LIMIT
        lda VAL+1
        sta LIMIT+1
        lda #1
        sta STEP
        lda #0
        sta STEP+1
        jsr peekc
        cmp #T_STEP
        bne @search
        jsr advance
        jsr expr
        lda VAL
        sta STEP
        lda VAL+1
        sta STEP+1
        ; A loop with the same variable is replaced, along with those inside
        ; it. A program may have jumped out of them.
@search:
        ldx #0
@look:  cpx LOOPS
        beq @store
        lda LOOPSTK,x
        cmp LOOPVAR
        beq @store
        txa
        clc
        adc #9
        tax
        bne @look       ; always
@store: cpx #72
        bcs toodeep
        ldy #0
@copy:  lda LOOPVAR,y
        sta LOOPSTK,x
        inx
        iny
        cpy #9
        bne @copy
        stx LOOPS
        jmp next

endfor: ldx #$FF        ; matches any loop
        jsr peekc
        cmp #'A'
        bcc @search
        cmp #'Z'+1
        bcs @search
        jsr getvar
@search:
        stx TMP
        ldx LOOPS
@down:  txa
        beq @none
        sec
        sbc #9
        tax
        lda TMP
        bmi @found
        cmp LOOPSTK,x
        bne @down
@found: ldy LOOPSTK,x
        clc
        lda VARS,y
        adc LOOPSTK+3,x
        sta VARS,y
        sta LEFT
        lda VARS+1,y
        adc LOOPSTK+4,x
        sta VARS+1,y
        sta LEFT+1
        lda LOOPSTK+1,x
        sta VAL
        lda LOOPSTK+2,x
        sta VAL+1
        jsr compare
        ldy LOOPSTK+4,x
        bmi @backward
        and #$03        ; up to the limit
        bpl @decide     ; always
@backward:
        and #$06        ; down to the limit
@decide:
        beq @finished
        ldy #0
@again: lda LOOPSTK+5,x
        sta TXT,y
        inx
        iny
        cpy #4
        bne @again
        txa
        clc
        adc #5
        tax
@finished:
        stx LOOPS
        jmp next
@none:  lda #<errnext
        ldy #>errnext
        jmp fail

end:    jmp prompt
stop:   jmp stopped
rem:    jmp eol

run:    jsr clrvars
        jsr peekc
        jsr isdigit
        bcs @first
        jmp goto
@first: lda #<PROG
        sta LINE
        lda #>PROG
        sta LINE+1
        lda #1
        sta RUNNING
        jmp startline

new:    jsr clrprog
        jmp prompt

list:   lda #0
        sta NUM
        sta NUM+1
        sta LENGTH      ; zero lists everything
        jsr peekc
        jsr isdigit
        bcs @start
        jsr number
        lda VAL
        sta NUM
        lda VAL+1
        sta NUM+1
        inc LENGTH
@start: lda LENGTH
        pha
        jsr findline
@line:  ldy #0
        lda (PTR),y
        beq @end
        lda KEY
        cmp #$83
        beq @end
        ldy #1
        lda (PTR),y
        sta VAL
        iny
        lda (PTR),y
        sta VAL+1
        jsr printu
        lda #' '
        jsr putc
        ldy #3
@char:  lda (PTR),y
        beq @done
        bmi @word
        jsr putc
        jmp @more
@word:  sty START
        jsr putword
        ldy START
@more:  iny
        bne @char       ; always
@done:  jsr crlf
        jsr nextptr
        pla
        pha
        beq @line
@end:   pla
        lda STROBE
        jmp next

clear:  jsr home
        jmp next

text:   jsr settext
        jsr home
        jmp next

; Selects lo-res graphics with four lines of text and clears the picture.
graphics:
        lda #0
        sta WNDTOP
        ldx #19
@row:   lda rowlow,x
        sta DST
        lda rowhigh,x
        sta DST+1
        ldy #39
        lda #0
@clear: sta (DST),y
        dey
        bpl @clear
        dex
        bpl @row
        lda #20
        sta WNDTOP
        jsr home
        lda $C056
        lda $C053
        lda $C054
        lda $C050
        jmp next

color:  jsr expr
        lda VAL
        and #$0F
        sta INK
        asl a
        asl a
        asl a
        asl a
        ora INK
        sta INK
        jmp next

; Changes one block. A byte holds two of them, one above the other.
plot:   jsr expr
        lda #40
        jsr below
        pha
        lda #','
        jsr expect
        jsr expr
        lda #48
        jsr below
        lsr a
        tax
        lda #$0F        ; the upper block is in the lower half
        bcc @upper
        lda #$F0
@upper: sta TMP
        lda rowlow,x
        sta DST
        lda rowhigh,x
        sta DST+1
        pla
        tay
        lda (DST),y
        eor INK
        and TMP
        eor (DST),y     ; replaces only the bits in TMP
        sta (DST),y
        jmp next

; Returns VAL in A if it is below A.
below:  sta TMP
        lda VAL+1
        bne @bad
        lda VAL
        cmp TMP
        bcs @bad
        rts
@bad:   jmp range

poke:   jsr expr
        lda VAL
        pha
        lda VAL+1
        pha
        lda #','
        jsr expect
        jsr expr
        pla
        sta PTR+1
        pla
        sta PTR
        lda VAL
        ldy #0
        sta (PTR),y
        jmp next

call:   jsr expr
        jsr @indirect
        cld
        jmp next
@indirect:
        jmp (VAL)

vtab:   jsr place
        cmp #24
        bcs badplace
        sta CV
        jsr setrow
        jmp next
htab:   jsr place
        cmp #40
        bcs badplace
        sta CH
        jmp next
badplace:
        jmp range
; Reads a position that counts from one and returns it counted from zero.
place:  jsr expr
        lda VAL+1
        bne badplace
        ldx VAL
        dex
        txa
        rts

; Starts the card in a slot. Cards that can do so have $20 as their second byte.
boot:   jsr expr
        lda #8
        jsr below
        beq badplace
        ora #$C0
        sta PTR+1
        ldy #1
        sty PTR
        dey
        lda (PTR),y
        cmp #$20
        bne @none
        dec PTR
        ldx #$FF
        txs
        jmp (PTR)
@none:  lda #<errslot
        ldy #>errslot
        jmp fail

; Prints all words that BASIC knows.
help:   lda #$80
@word:  sta START
        jsr putword
        lda #' '
        jsr putc
        lda CH
        cmp #33
        bcc @same
        jsr crlf
@same:  inc START
        lda START
        cmp #LASTTOKEN+1
        bne @word
        jsr crlf
        jmp next

; ---- Tables ----

handlers:
        .word print-1, input-1, if-1, goto-1, gosub-1, return-1, for-1
        .word endfor-1, end-1, stop-1, rem-1, list-1, run-1, new-1
        .word clear-1, text-1, graphics-1, color-1, plot-1, poke-1, call-1
        .word vtab-1, htab-1, let-1, boot-1, help-1
STATEMENTS = 26

; The words in the order of their tokens, which start at $80. The last letter
; of each has bit 7 set. Longer operators come before those they start with.
keywords:
        .byte "PRIN", 'T'|$80, "INPU", 'T'|$80, "I", 'F'|$80
        .byte "GOT", 'O'|$80, "GOSU", 'B'|$80, "RETUR", 'N'|$80
        .byte "FO", 'R'|$80, "NEX", 'T'|$80, "EN", 'D'|$80
        .byte "STO", 'P'|$80, "RE", 'M'|$80, "LIS", 'T'|$80
        .byte "RU", 'N'|$80, "NE", 'W'|$80, "HOM", 'E'|$80
        .byte "TEX", 'T'|$80, "G", 'R'|$80, "COLOR", '='|$80
        .byte "PLO", 'T'|$80, "POK", 'E'|$80, "CAL", 'L'|$80
        .byte "VTA", 'B'|$80, "HTA", 'B'|$80, "LE", 'T'|$80
        .byte "BOO", 'T'|$80, "HEL", 'P'|$80
        .byte "THE", 'N'|$80, "T", 'O'|$80, "STE", 'P'|$80
        .byte "<", '='|$80, ">", '='|$80, "<", '>'|$80, '<'|$80
        .byte '='|$80, '>'|$80, '+'|$80, '-'|$80, '*'|$80, '/'|$80
        .byte "MO", 'D'|$80, "AN", 'D'|$80, "O", 'R'|$80
        .byte "NO", 'T'|$80, "AB", 'S'|$80, "RN", 'D'|$80
        .byte "PEE", 'K'|$80, "SG", 'N'|$80, "KE", 'Y'|$80
        .byte "CHR", '$'|$80, "HEX", '$'|$80, 0

T_PRINT = $80
T_REM = $8A
T_THEN = $9A
T_TO = $9B
T_STEP = $9C
T_FIRSTOP = $9D
T_EQUAL = $A1
T_PLUS = $A3
T_MINUS = $A4
OPERATORS = 13
T_NOT = $AA
T_ABS = $AB
T_PEEK = $AD
T_SGN = $AE
T_KEY = $AF
T_CHR = $B0
T_HEX = $B1
LASTTOKEN = $B1

; An error, its line number and the word OOPS have to fit in one row.
msgprompt:
        .text "II>"
        .byte 0
msgfree:
        .text " BYTES FREE."
        .byte $0D
        .text "TYPE HELP FOR A LIST OF WORDS."
        .byte $0D, $0D, 0
msgoops:
        .text "OOPS: "
        .byte 0
msgline:
        .text " IN LINE "
        .byte 0
msgstop:
        .text "STOPPED"
        .byte 0
msgbreak:
        .text "BRK AT $"
        .byte 0
errsyntax:
        .text "NOT UNDERSTOOD"
        .byte 0
errbig: .text "NUMBER TOO BIG"
        .byte 0
errrange:
        .text "NUMBER OUT OF RANGE"
        .byte 0
errzero:
        .text "CANNOT DIVIDE BY 0"
        .byte 0
errline:
        .text "NO SUCH LINE"
        .byte 0
errfull:
        .text "MEMORY IS FULL"
        .byte 0
errdeep:
        .text "NESTED TOO DEEPLY"
        .byte 0
errnext:
        .text "NEXT HAS NO FOR"
        .byte 0
errreturn:
        .text "RETURN HAS NO GOSUB"
        .byte 0
errdirect:
        .text "PROGRAM LINES ONLY"
        .byte 0
errslot:
        .text "SLOT CANNOT START"
        .byte 0
