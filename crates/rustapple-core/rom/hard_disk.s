; The firmware of the hard disk controller, written for this project.
; (REQ-DISK-005)
;
; SLOT is defined by the program that assembles this file. Programs find the
; card by the second, fourth, sixth and eighth byte and then call the driver
; with their request in page zero, as the ProDOS block interface describes.

COMMAND = $42           ; read is 1, write is 2, and 0 asks for the status
UNIT    = $43           ; the slot in bits 4 to 6, the drive in bit 7
BUFFER  = $44           ; two bytes
BLOCK   = $46           ; two bytes

PORT    = $C080+SLOT*16
SELECT  = PORT          ; write the unit
NUMBER  = PORT+1        ; write the block, two bytes
EXECUTE = PORT+3        ; write the command, read the error
DATA    = PORT+4        ; the next byte of the block
BLOCKS  = PORT+5        ; read the size of the volume, two bytes

        .org $C000+SLOT*256

        lda #$20        ; these four values identify the card
        ldx #$00
        ldy #$03
        lda #$3C

; Loads the first block and starts it.
        lda #1
        sta COMMAND
        lda #SLOT*16
        sta UNIT
        lda #0
        sta BUFFER
        sta BLOCK
        sta BLOCK+1
        lda #$08
        sta BUFFER+1
        jsr driver
        bcs @failed
        lda $0800       ; a volume that can start has a one here
        cmp #1
        bne @failed
        ldx #SLOT*16
        jmp $0801
@failed:
        jmp $FF69       ; give up and return to the monitor

driver: lda UNIT
        sta SELECT
        lda BLOCK
        sta NUMBER
        lda BLOCK+1
        sta NUMBER+1
        lda COMMAND
        sta EXECUTE
        lda EXECUTE
        bne @error
        ldx BLOCKS
        ldy BLOCKS+1
        lda COMMAND
        beq @done       ; status
        cmp #2
        beq @write
        bcs @done       ; format has nothing to copy
        ; Copy the block, 256 bytes at a time.
        ldy #0
@low:   lda DATA
        sta (BUFFER),y
        iny
        bne @low
        inc BUFFER+1
@high:  lda DATA
        sta (BUFFER),y
        iny
        bne @high
        dec BUFFER+1    ; leave the request as it was
@done:  lda #0
        clc
        rts
@error: sec
        rts

@write: ldy #0
@from:  lda (BUFFER),y
        sta DATA
        iny
        bne @from
        inc BUFFER+1
@upper: lda (BUFFER),y
        sta DATA
        iny
        bne @upper
        dec BUFFER+1
        jmp @done
