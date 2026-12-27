; Fixed addresses at the top of the ROM. (REQ-CORE-005, REQ-CORE-017)
;
; Programs written for an Apple II call the system at well-known addresses.
; The ones that small machine code programs need most are provided here, so
; that they run with this ROM too.

        .org $FBB3
MODEL:  .byte $EA       ; tells the models apart, set when the ROM is built
        .org $FBC0
        .byte $EA

        .org $FC58      ; clear the screen
        jmp home
        .org $FCA8      ; wait, longer for larger values of A
        jmp wait
        .org $FD0C      ; read a key into A, with the high bit set
        jsr getkey
        ora #$80
        rts
        .org $FD8E      ; end the line
        jmp crlf
        .org $FDDA      ; print A as two hexadecimal digits
        jmp prbyte
        .org $FDED      ; print the character in A
        jmp putc
        .org $FF3A      ; sound the bell
        jmp bell
        .org $FF69      ; return to the prompt
        jmp warm

        .org $FFFA
        .word warm, reset, break
