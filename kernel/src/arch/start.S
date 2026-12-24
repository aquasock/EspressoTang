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
	li	t0, 3
	csrs	MCACHE_CTL, t0
	fence.i
	la	t0, __bss_start
	la	t1, __bss_end
1:	bgeu	t0, t1, 2f
	sw	zero, 0(t0)
	addi	t0, t0, 4
	j	1b
2:	call	kernel_main
3:	j	3b

	/* mscratch holds the trap stack's top, or 0 while a trap is being
	 * handled, so a trap inside the handler is seen before it can overwrite
	 * the first one's frame. trap_handler returns the frame to resume. */
	.text
	.balign	4
	.globl	trap_entry
trap_entry:
	csrrw	sp, mscratch, sp
	beqz	sp, nested
	addi	sp, sp, -FRAME
	sw	x1, 4(sp)
	.irp	n, 3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31
	sw	x\n, 4*\n(sp)
	.endr
	csrrw	t0, mscratch, zero
	sw	t0, 8(sp)
	csrr	t0, mepc
	csrr	t1, mstatus
	csrr	t2, mcause
	csrr	t3, mtval
	sw	t0, 128(sp)
	sw	t1, 132(sp)
	sw	t2, 136(sp)
	sw	t3, 140(sp)
	mv	a0, sp
	call	trap_handler
	mv	sp, a0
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

	/* A second one here has nowhere to go: stop in place. */
nested:
	la	sp, __fault_stack_top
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

	/* u32 ecall_probe(void): load every register but x0, sp, gp and tp with
	 * a value of its own, ecall, and return a mask of those that changed.
	 * a7 = 0 is the call the handler answers by returning unchanged. */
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
	li	a7, 0
	ecall
	/* a7 is free now: gather the differences in it. */
	sw	a0, 56(sp)
	sw	t0, 60(sp)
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

	.section .bss.trap_stack, "aw", @nobits
	.balign	16
	.space	8192
__trap_stack_top:
