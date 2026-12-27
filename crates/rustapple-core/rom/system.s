; The system half of the ROM built into RustApple II.
;
; It starts the machine, shows the logo and looks after the screen and the
; keyboard. The other half, basic.s, uses its routines. Everything here was
; written for this project. (REQ-CORE-017, REQ-VIDEO-006)

; ---- Page zero ----

WNDTOP  = $22           ; first row that scrolls
CH      = $24           ; column of the cursor
CV      = $25           ; row of the cursor
BASL    = $28           ; address of the cursor's row, two bytes
INK   = $30           ; lo-res colour, the same in both halves
SRC     = $3A           ; general pointers, two bytes each
DST     = $3C
TMP     = $3E
SCRATCH = $3F
MAGIC   = $B4           ; two bytes that survive a reset

; ---- Hardware ----

KEY     = $C000         ; last key, bit 7 set if it is new
STROBE  = $C010         ; clears that bit
SPEAKER = $C030

LOGO    = $E800         ; 160 lines of 25 bytes
WIDTH   = 25

        .org $D000

; Starts the machine. If BASIC was already running, the program in memory
; survives.
reset:  cld
        ldx #$FF
        txs
        lda $C082       ; keep the ROM visible
        lda STROBE
        jsr settext
        jsr home
        lda MAGIC
        cmp #$52
        bne cold
        lda MAGIC+1
        cmp #$41
        bne cold
        jmp prompt

cold:   jsr splash
        jsr settext
        jsr home
        jsr emblem
        jsr basicinit
        lda #$52
        sta MAGIC
        lda #$41
        sta MAGIC+1
        jmp prompt

; ---- Start screen ----

; Shows the logo in hi-res graphics with the name below. It stays for about
; two seconds or until a key is pressed.
splash: lda #0
        sta DST
        lda #$20
        sta DST+1
        ldx #$20        ; pages of hi-res memory
        lda #0
        tay
@clear: sta (DST),y
        iny
        bne @clear
        inc DST+1
        dex
        bne @clear

        lda #<LOGO
        sta SRC
        lda #>LOGO
        sta SRC+1
        ; X counts the lines. Hi-res lines are spread over memory: the lowest
        ; three bits of the line choose a block of 1K, the next three a group
        ; of 128 bytes, and the top two a third of that group.
@line:  txa
        and #$07
        asl a
        asl a
        ora #$20
        sta DST+1
        txa
        lsr a
        lsr a
        lsr a
        lsr a
        and #$03
        ora DST+1
        sta DST+1
        txa
        and #$08
        asl a
        asl a
        asl a
        asl a
        sta DST
        txa
        and #$C0        ; 64 times the third, and we want 40 times
        lsr a
        sta TMP
        lsr a
        lsr a
        clc
        adc TMP
        adc DST
        adc #8          ; left margin, a multiple of two to keep the colours
        sta DST
        ldy #WIDTH-1
@copy:  lda (SRC),y
        sta (DST),y
        dey
        bpl @copy
        lda SRC
        clc
        adc #WIDTH
        sta SRC
        bcc @same
        inc SRC+1
@same:  inx
        cpx #160
        bne @line

        lda #21
        ldx #14
        jsr moveto
        lda #<name
        ldy #>name
        jsr puts
        lda #22
        ldx #5
        jsr moveto
        lda #<motto
        ldy #>motto
        jsr puts
        lda $C057       ; hi-res
        lda $C053       ; with four lines of text
        lda $C054       ; page one
        lda $C050       ; graphics on

        ldx #10
@wait:  lda KEY
        bmi @key
        lda #$E0
        jsr wait
        dex
        bne @wait
@key:   lda STROBE
        rts

name:   .text "RUSTAPPLE II"
        .byte 0
motto:  .text "A NEW MACHINE IN AN OLD SPIRIT"
        .byte 0

; Draws the small logo from text blocks, with the title beside it.
emblem: lda #<blocks
        sta SRC
        lda #>blocks
        sta SRC+1
        ldx #1
@row:   stx CV
        jsr setrow
        lda #2
        sta CH
@next:  ldy #0
        lda (SRC),y
        inc SRC
        bne @same
        inc SRC+1
@same:  cmp #0
        beq @end
        cmp #'#'
        bne @blank
        lda #$20        ; an inverse space, which is a solid block
        ldy CH
        sta (BASL),y
@blank: inc CH
        bne @next       ; always
@end:   inx
        cpx #12
        bne @row

        lda #5
        ldx #22
        jsr moveto
        lda #<name
        ldy #>name
        jsr puts
        lda #7
        ldx #22
        jsr moveto
        lda #<title
        ldy #>title
        jsr puts
        lda #13
        ldx #0
        jmp moveto

title:  .text "BASIC 1.0"
        .byte 0

blocks: .text "    ##  ##"
        .byte 0
        .text "  ##########"
        .byte 0
        .text " ############"
        .byte 0
        .text "###    #    ###"
        .byte 0
        .text "##### ### #####"
        .byte 0
        .text " #### ### ####"
        .byte 0
        .text "##### ### #####"
        .byte 0
        .text "###    #    ###"
        .byte 0
        .text " ############"
        .byte 0
        .text "  ##########"
        .byte 0
        .text "    ##  ##"
        .byte 0

; ---- Screen ----

; Shows text page one and lets all of it scroll.
settext:
        lda $C051
        lda $C054
        lda $C056
        lda #0
        sta WNDTOP
        lda #23
        sta CV
; Points BASL at the row in CV. Changes only A.
setrow: stx TMP
        ldx CV
        lda rowlow,x
        sta BASL
        lda rowhigh,x
        sta BASL+1
        ldx TMP
        rts

; Moves the cursor to row A, column X.
moveto: sta CV
        stx CH
        jmp setrow

; Clears the scrolling part of the screen and moves the cursor to its start.
home:   lda WNDTOP
        sta CV
@row:   jsr setrow
        jsr clrrow
        inc CV
        lda CV
        cmp #24
        bne @row
        lda WNDTOP
        ldx #0
        beq moveto      ; always

; Fills the row at BASL with spaces.
clrrow: ldy #39
        lda #$A0
@loop:  sta (BASL),y
        dey
        bpl @loop
        rts

; Prints the character in A and keeps all registers. The high bit does not
; matter. Return, backspace and the bell have their usual effect.
putc:   pha
        sta SCRATCH
        txa
        pha
        tya
        pha
        lda SCRATCH
        ora #$80
        cmp #$8D
        beq @return
        cmp #$88
        beq @back
        cmp #$87
        beq @bell
        cmp #$A0
        bcc @done       ; other control characters do nothing
        cmp #$E0
        bcc @show
        ldx MODEL       ; only the IIe has lowercase letters
        cpx #$06
        beq @show
        and #$DF
@show:  ldy CH
        sta (BASL),y
        inc CH
        lda CH
        cmp #40
        bcc @done
@return:
        jsr newline
        jmp @done
@bell:  jsr bell
        jmp @done
@back:  dec CH
        bpl @done
        lda #0
        sta CH
        lda CV
        cmp WNDTOP
        beq @done
        lda #39
        sta CH
        dec CV
        jsr setrow
@done:  pla
        tay
        pla
        tax
        pla
        rts

; Ends the line.
crlf:   lda #$0D
        jmp putc

; Moves to the next row and scrolls if there is none.
newline:
        lda #0
        sta CH
        inc CV
        lda CV
        cmp #24
        bcc @fits
        dec CV
        ldx WNDTOP
@row:   cpx #23
        beq @last
        lda rowlow,x
        sta BASL
        lda rowhigh,x
        sta BASL+1
        lda rowlow+1,x
        sta DST
        lda rowhigh+1,x
        sta DST+1
        ldy #39
@copy:  lda (DST),y
        sta (BASL),y
        dey
        bpl @copy
        inx
        bne @row        ; always
@last:  jsr setrow
        jmp clrrow
@fits:  jmp setrow

; Prints the text at A (low) and Y (high), which ends with a zero.
puts:   sta SRC
        sty SRC+1
        ldy #0
@loop:  lda (SRC),y
        beq @end
        jsr putc
        iny
        bne @loop
@end:   rts

; Prints A as two hexadecimal digits.
prbyte: pha
        lsr a
        lsr a
        lsr a
        lsr a
        jsr @digit
        pla
        and #$0F
@digit: cmp #10
        bcc @number
        adc #6          ; the carry is set, so this adds seven
@number:
        adc #'0'
        jmp putc

; Where each of the 24 rows begins in text page one.
rowlow: .byte $00, $80, $00, $80, $00, $80, $00, $80
        .byte $28, $A8, $28, $A8, $28, $A8, $28, $A8
        .byte $50, $D0, $50, $D0, $50, $D0, $50, $D0
rowhigh:
        .byte $04, $04, $05, $05, $06, $06, $07, $07
        .byte $04, $04, $05, $05, $06, $06, $07, $07
        .byte $04, $04, $05, $05, $06, $06, $07, $07

; ---- Keyboard ----

; Waits for a key and returns its ASCII code in A. Keeps X. The time it takes
; the user to press one feeds the random numbers.
getkey: ldy CH
        lda (BASL),y
        pha
        lda #$60        ; a flashing block
        sta (BASL),y
@wait:  inc SEED
        bne @look
        inc SEED+1
@look:  lda KEY
        bpl @wait
        sta STROBE
        and #$7F
        sta SCRATCH
        pla
        sta (BASL),y
        lda SCRATCH
        rts

; ---- Sound and time ----

; Waits for a time that grows with the square of A. Keeps X and Y.
wait:   sta TMP
@outer: lda TMP
@inner: sec
        sbc #1
        bne @inner
        dec TMP
        bne @outer
        rts

; Makes a short tone.
bell:   ldy #160
@loop:  lda #11
        jsr wait
        lda SPEAKER
        dey
        bne @loop
        rts
