| The driver for hard disks that contain only a file system (REQ-MAC-014).
|
| The ROM loads it into the system's memory and calls its beginning with the
| number of the disk in D5. It adds itself to the drivers and the disk to the
| drives. All access goes through the SCSI calls of the system.
|
| `driver.bin` is made from this file. `driver/build.sh` shows how.

        .equ    FIRST, 64               | first block of the file system

        .equ    UTABLE, 0x11C           | table of drivers
        .equ    DRIVES, 0x30A           | first drive
        .equ    VOLUMES, 0x358          | first mounted volume
        .equ    JIODONE, 0x8FC          | end of a request

        .equ    DRVRINSTALL, 0xA03D
        .equ    POSTEVENT, 0xA02F
        .equ    ADDDRIVE, 0xA04E
        .equ    SCSIDISPATCH, 0xA815

start:  bra.s   init
        .word   0
blocks: .long   0                       | set to the size of the file system

| Installs the driver and the drive.
init:   movem.l %d0-%d7/%a0-%a6,-(%sp)
        andi.w  #7,%d5
        moveq   #-33,%d4
        sub.w   %d5,%d4                 | the driver's number
        lea     driver(%pc),%a0
        move.w  %d4,%d0
        .word   DRVRINSTALL
        tst.w   %d0
        bne.s   leave

| The call leaves some fields to us. The driver counts as open at once.
        move.w  %d4,%d0
        not.w   %d0
        lsl.w   #2,%d0
        movea.l UTABLE.w,%a1
        movea.l (%a1,%d0.w),%a1
        movea.l (%a1),%a1
        lea     driver(%pc),%a0
        move.l  %a0,(%a1)
        move.w  #0x6F20,4(%a1)
        move.w  %d4,24(%a1)

| Find a number that no drive has.
        moveq   #8,%d3
search: move.l  DRIVES.w,%d0
check:  beq.s   found
        movea.l %d0,%a1
        cmp.w   6(%a1),%d3
        beq.s   taken
        move.l  (%a1),%d0
        bra.s   check
taken:  addq.w  #1,%d3
        bra.s   search

found:  lea     drive(%pc),%a0
        move.l  blocks(%pc),%d0
        move.w  %d0,12(%a0)
        swap    %d0
        move.w  %d0,14(%a0)
        move.w  %d3,%d0
        swap    %d0
        move.w  %d4,%d0
        .word   ADDDRIVE
leave:  movem.l (%sp)+,%d0-%d7/%a0-%a6
        rts

| The entry in the list of drives, after four bytes of flags. 8 stands for a
| disk that cannot be ejected.
        .byte   0, 8, 0, 0
drive:  .long   0
        .word   1, 0, 0, 0, 0, 0

driver: .word   0x6F00, 30, 0, 0
        .word   open-driver, prime-driver, control-driver
        .word   status-driver, open-driver
        .byte   10
        .ascii  ".RustApple"
        .even

| Opening and closing need no work.
open:   moveq   #0,%d0
        rts

| Answers a call: nothing to do for stopping, checking, formatting and ejecting.
| 21 and 22 ask for the icon, and 65 comes twice a second.
control:
        move.w  26(%a0),%d1
        moveq   #0,%d0
        cmpi.w  #1,%d1
        beq     back                    | stopping never uses the queue
        cmpi.w  #5,%d1
        beq     done
        cmpi.w  #6,%d1
        beq     done
        cmpi.w  #7,%d1
        beq     done
        cmpi.w  #65,%d1
        beq.s   mount
        subi.w  #21,%d1
        cmpi.w  #1,%d1
        bhi.s   unknown
        move.l  %a1,-(%sp)
        lea     icon(%pc),%a1
        move.l  %a1,28(%a0)
        movea.l (%sp)+,%a1
        bra     done
unknown:
        moveq   #-17,%d0
        bra     done

| Once programs run, tells them about the disk unless it is in use already, as
| the one is from which the system has started.
mount:  andi.w  #0xDFFF,4(%a1)          | never call again
        movem.l %d2/%a0-%a1,-(%sp)
        move.w  drive+6(%pc),%d2
        move.l  VOLUMES.w,%d0
next:   beq.s   tell
        movea.l %d0,%a0
        cmp.w   72(%a0),%d2
        beq.s   told
        move.l  (%a0),%d0
        bra.s   next
tell:   movea.w #7,%a0                  | a disk was inserted
        moveq   #0,%d0
        move.w  %d2,%d0
        .word   POSTEVENT
told:   movem.l (%sp)+,%d2/%a0-%a1
        moveq   #0,%d0
        bra     done

status: moveq   #-18,%d0

| Ends a request with the result in D0. Those outside the queue just return.
done:   btst    #1,6(%a0)
        bne.s   direct
        move.l  JIODONE.w,-(%sp)
        rts
direct: move.w  %d0,16(%a0)
back:   rts

| Reads or writes.
prime:  movem.l %d2-%d6/%a0-%a2,-(%sp)
        moveq   #9,%d0
        move.l  16(%a1),%d3
        lsr.l   %d0,%d3
        addi.l  #FIRST,%d3              | block
        move.l  36(%a0),%d4             | bytes
        movea.l 32(%a0),%a2             | place in memory
        move.w  24(%a1),%d5
        not.w   %d5
        subi.w  #32,%d5                 | number of the disk
        clr.l   40(%a0)
        moveq   #5,%d6                  | the call for reading
        cmpi.b  #3,7(%a0)
        bne.s   isread
        moveq   #6,%d6                  | and for writing
isread: moveq   #0,%d0
        tst.l   %d4
        beq.s   ready
        bsr.s   move
        movem.l 20(%sp),%a0-%a1
        tst.w   %d0
        bne.s   ready
        move.l  %d4,40(%a0)
        add.l   %d4,16(%a1)
ready:  movem.l (%sp)+,%d2-%d6/%a0-%a2
        bra.s   done

| Moves D4 bytes between memory at A2 and block D3 of disk D5. The result is in
| D0. The stack has, from the bottom, the two transfer instructions, the command,
| the status and the message.
move:   link    %a6,#-34
        move.w  #1,-34(%a6)             | move and advance
        move.l  %a2,-32(%a6)
        move.l  %d4,-28(%a6)
        move.w  #7,-24(%a6)             | stop
        move.w  #0x2800,-14(%a6)
        cmpi.w  #6,%d6
        bne.s   1f
        move.w  #0x2A00,-14(%a6)
1:      move.l  %d3,-12(%a6)
        moveq   #9,%d0
        move.l  %d4,%d1
        lsr.l   %d0,%d1
        lsl.l   #8,%d1                  | the count is at an odd address
        move.l  %d1,-8(%a6)

        clr.w   -(%sp)
        move.w  #1,-(%sp)               | take the bus
        .word   SCSIDISPATCH
        tst.w   (%sp)+
        bne.s   failed
        clr.w   -(%sp)
        move.w  %d5,-(%sp)
        move.w  #2,-(%sp)               | select the disk
        .word   SCSIDISPATCH
        tst.w   (%sp)+
        bne.s   failed
        clr.w   -(%sp)
        pea     -14(%a6)
        move.w  #10,-(%sp)
        move.w  #3,-(%sp)               | send the command
        .word   SCSIDISPATCH
        move.w  (%sp)+,%d2
        bne.s   finish
        clr.w   -(%sp)
        pea     -34(%a6)
        move.w  %d6,-(%sp)              | move the data
        .word   SCSIDISPATCH
        move.w  (%sp)+,%d2
finish: clr.w   -(%sp)
        pea     -4(%a6)
        pea     -2(%a6)
        move.l  #600,-(%sp)             | wait up to ten seconds
        move.w  #4,-(%sp)               | get the result
        .word   SCSIDISPATCH
        or.w    (%sp)+,%d2
        bne.s   failed
        moveq   #2,%d0
        and.w   -4(%a6),%d0
        bne.s   failed
        moveq   #0,%d0
        bra.s   over
| A disk refuses to write only if it is locked.
failed: moveq   #-36,%d0
        cmpi.w  #6,%d6
        bne.s   over
        moveq   #-44,%d0
over:   unlk    %a6
        rts

| A hard disk seen from the front, then its outline, then where it is.
icon:
        .long   0x00000000, 0x00000000, 0x00000000, 0x00000000
        .long   0x00000000, 0x00000000, 0x00000000, 0x00000000
        .long   0x00000000, 0x00000000, 0x3FFFFFFC, 0x40000002
        .long   0x40000002, 0x4FFFFFF2, 0x40000002, 0x40000002
        .long   0x40000002, 0x40000002, 0x47000002, 0x47000002
        .long   0x40000002, 0x40000002, 0x3FFFFFFC, 0x0F0000F0
        .long   0x0F0000F0, 0x00000000, 0x00000000, 0x00000000
        .long   0x00000000, 0x00000000, 0x00000000, 0x00000000
        .long   0x00000000, 0x00000000, 0x00000000, 0x00000000
        .long   0x00000000, 0x00000000, 0x00000000, 0x00000000
        .long   0x00000000, 0x00000000, 0x3FFFFFFC, 0x7FFFFFFE
        .long   0x7FFFFFFE, 0x7FFFFFFE, 0x7FFFFFFE, 0x7FFFFFFE
        .long   0x7FFFFFFE, 0x7FFFFFFE, 0x7FFFFFFE, 0x7FFFFFFE
        .long   0x7FFFFFFE, 0x7FFFFFFE, 0x3FFFFFFC, 0x0F0000F0
        .long   0x0F0000F0, 0x00000000, 0x00000000, 0x00000000
        .long   0x00000000, 0x00000000, 0x00000000, 0x00000000
        .byte   9
        .ascii  "SCSI port"
        .even
