/* SPDX-License-Identifier: GPL-3.0-or-later
 *
 * Kernel entry, trap entry and exit, and the return to the boot ROM, for the
 * AE350's A25 core in machine mode.
 */
	.equ	MCACHE_CTL, 0x7ca	/* bit 0 I-cache, bit 1 D-cache */
	.equ	MCCTLCOMMAND, 0x7cc
	.equ	L1D_WBINVAL_ALL, 6
	.equ	PLMT, 0xe6000000	/* mtime +0, mtimecmp +8 */
	.equ	BOOT_ROM, 0x80000000
	.equ	FRAME, 144		/* TrapFrame: x0..x31, then four CSRs */

	.section .text.start, "ax"
	.globl	_start
_start:
	csrw	mie, zero
	csrci	mstatus, 8
	.option push
	.option norelax
	la	gp, __global_pointer$
	.option pop
	la	sp, __stack_top
	la	t0, trap_entry
	csrw	mtvec, t0
	la	t0, __trap_stack_top
	csrw	mscratch, t0
	/* FS off: frames hold no FP registers, so an FP instruction must trap. */
	li	t0, 3 << 13
	csrc	mstatus, t0
	li	t0, 3
	csrs	MCACHE_CTL, t0
	fence.i
	la	t0, __bss_start
	la	t1, __bss_end
1:	bgeu	t0, t1, 2f
	sw	zero, 0(t0)
	addi	t0, t0, 4
	j	1b
	/* /dev/kernel gives out the image as it was loaded. */
2:	la	t0, __data_start
	la	t1, __data_end
	la	t2, __data_copy
4:	bgeu	t0, t1, 5f
	lw	t3, 0(t0)
	sw	t3, 0(t2)
	addi	t0, t0, 4
	addi	t2, t2, 4
	j	4b
5:	call	kernel_main
3:	j	3b

	/* mscratch holds the trap stack's top, or while a trap is being handled
	 * the double-fault stack's, so a trap inside the handler is seen and does
	 * not overwrite the first one's frame. It is never a low address: the
	 * stack guard checks what is swapped into sp here. The handler changes tasks by changing the frame. */
	.text
	.balign	4
	.globl	trap_entry
trap_entry:
	csrrw	sp, mscratch, sp
	addi	sp, sp, -FRAME
	sw	zero, 0(sp)
	sw	x1, 4(sp)
	.irp	n, 3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31
	sw	x\n, 4*\n(sp)
	.endr
	la	t1, __fault_stack_top
	addi	t2, sp, FRAME
	beq	t1, t2, nested
	csrrw	t0, mscratch, t1
	sw	t0, 8(sp)
	csrr	t0, mepc
	csrr	t1, mstatus
	csrr	t2, mcause
	csrr	t3, mtval
	sw	t0, 128(sp)
	sw	t1, 132(sp)
	sw	t2, 136(sp)
	sw	t3, 140(sp)
	.option push
	.option norelax
	la	gp, __global_pointer$	/* a program has its own */
	.option pop
	mv	a0, sp
	call	trap_handler
restore:
	la	t0, __trap_stack_top
	csrw	mscratch, t0
	lw	t0, 128(sp)
	lw	t1, 132(sp)
	csrw	mepc, t0
	csrw	mstatus, t1
	lw	x1, 4(sp)
	.irp	n, 3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31
	lw	x\n, 4*\n(sp)
	.endr
	lw	sp, 8(sp)
	mret

	/* void resume_frame(const TrapFrame *): leave this stack for good. */
	.globl	resume_frame
resume_frame:
	csrci	mstatus, 8
	mv	sp, a0
	j	restore

	/* A second one here has nowhere to go: stop in place. */
nested:
	la	t0, stopped
	csrw	mtvec, t0
	csrr	a0, mcause
	csrr	a1, mepc
	csrr	a2, mtval
	j	double_fault
	.balign	4
stopped:
	j	stopped

	/* Back to the boot ROM as after reset. No interrupt may follow into it,
	 * and nothing touches memory between the write-back and the jump. */
	.globl	reboot_to_rom
reboot_to_rom:
	csrci	mstatus, 8
	csrw	mie, zero
	li	t0, PLMT
	li	t1, -1
	sw	t1, 12(t0)
	sw	t1, 8(t0)
	li	t0, L1D_WBINVAL_ALL
	csrw	MCCTLCOMMAND, t0
	li	t0, 3
	csrc	MCACHE_CTL, t0
	fence.i
	li	t0, BOOT_ROM
	jr	t0

	/* start_image(from a0, to a1, length a2, entry a3): the image takes the place
	 * of this code, so what copies it runs in the block RAM, where the stack
	 * of the start was. It uses no stack. The image starts as from the ROM,
	 * with nothing of it left in the D-cache. */
	.globl	start_image
start_image:
	csrci	mstatus, 8
	csrw	mie, zero
	li	t0, PLMT
	li	t1, -1
	sw	t1, 12(t0)
	sw	t1, 8(t0)
	add	a2, a1, a2
	la	t0, mover
	la	t1, mover_end
	la	t2, __trap_stack_top
	mv	a4, t2
1:	lw	t3, 0(t0)
	sw	t3, 0(t2)
	addi	t0, t0, 4
	addi	t2, t2, 4
	bltu	t0, t1, 1b
	li	t0, L1D_WBINVAL_ALL
	csrw	MCCTLCOMMAND, t0
	fence.i
	jr	a4

	.balign	4
	.option push
	.option norvc
mover:
1:	lw	t0, 0(a0)
	sw	t0, 0(a1)
	addi	a0, a0, 4
	addi	a1, a1, 4
	bltu	a1, a2, 1b
	li	t0, L1D_WBINVAL_ALL
	csrw	MCCTLCOMMAND, t0
	li	t0, 3
	csrc	MCACHE_CTL, t0
	fence.i
	jr	a3
	.option pop
mover_end:

	/* u32 ecall_probe(void): load every register but x0, sp, gp and tp with
	 * a value of its own, ecall, and return a mask of those that changed.
	 * a7 = -1 is the call the handler answers by returning unchanged. */
	.globl	ecall_probe
ecall_probe:
	addi	sp, sp, -64
	sw	ra, 0(sp)
	.irp	n, 0,1,2,3,4,5,6,7,8,9,10,11
	sw	s\n, 4+4*\n(sp)
	.endr
	.irp	n, 1,5,6,7,8,9,10,11,12,13,14,15,16,18,19,20,21,22,23,24,25,26,27,28,29,30,31
	li	x\n, 0x5a000000 + \n * 0x10101
	.endr
	li	a7, -1
	ecall
	/* a7 is free now: gather the differences in it. */
	sw	a0, 56(sp)
	sw	t0, 60(sp)
	addi	a7, a7, 1
	bnez	a7, 9f
	.irp	n, 1,6,7,8,9,11,12,13,14,15,16,18,19,20,21,22,23,24,25,26,27,28,29,30,31
	li	t0, 0x5a000000 + \n * 0x10101
	beq	x\n, t0, 1f
	li	t0, 1 << \n
	or	a7, a7, t0
1:
	.endr
	lw	a0, 60(sp)
	li	t0, 0x5a000000 + 5 * 0x10101
	beq	a0, t0, 1f
	ori	a7, a7, 1 << 5
1:	lw	a0, 56(sp)
	li	t0, 0x5a000000 + 10 * 0x10101
	beq	a0, t0, 2f
	ori	a7, a7, 1 << 10
2:	mv	a0, a7
	j	3f
9:	li	a0, 1 << 17
3:	lw	ra, 0(sp)
	.irp	n, 0,1,2,3,4,5,6,7,8,9,10,11
	lw	s\n, 4+4*\n(sp)
	.endr
	addi	sp, sp, 64
	ret

	/* u32 register_soak(u32 *stop, u32 seed, u32 loops): give every register
	 * but x0, sp, gp and the scratch t0 a value made from its number and the
	 * seed, and compare them all until loops is used up or *stop is nonzero.
	 * Returns the first register found changed, or 0. A switch may land
	 * between any two instructions, those that check t0 included. */
	.globl	register_soak
register_soak:
	addi	sp, sp, -64
	sw	ra, 0(sp)
	.irp	n, 0,1,2,3,4,5,6,7,8,9,10,11
	sw	s\n, 4+4*\n(sp)
	.endr
	sw	tp, 52(sp)
	.irp	n, 1,4,6,7,8,9,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31
	li	x\n, \n * 0x10101
	add	x\n, x\n, a1
	.endr
1:
	.irp	n, 1,4,6,7,8,9,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31
	li	t0, \n * 0x10101
	add	t0, t0, a1
	beq	x\n, t0, 2f
	li	a0, \n
	j	4f
2:
	.endr
	lw	t0, 0(a0)
	bnez	t0, 3f
	addi	a2, a2, -1
	bnez	a2, 1b
3:	li	a0, 0
4:	lw	ra, 0(sp)
	.irp	n, 0,1,2,3,4,5,6,7,8,9,10,11
	lw	s\n, 4+4*\n(sp)
	.endr
	lw	tp, 52(sp)
	addi	sp, sp, 64
	ret
