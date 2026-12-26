/* SPDX-License-Identifier: GPL-2.0-or-later
 *
 * A C program's start. The kernel zeroed .bss and gives in a0 the arguments:
 * their number, then argv and the environment, each ended by a null.
 */
	.section .text.start, "ax"
	.globl	_start
_start:
	lla	t0, __blob
	sw	a0, 0(t0)
	call	__libc_init_array
	lla	t0, __blob
	lw	t0, 0(t0)
	lw	a0, 0(t0)
	addi	a1, t0, 4
	slli	a2, a0, 2
	add	a2, a2, a1
	addi	a2, a2, 4
	lla	t0, environ
	sw	a2, 0(t0)
	call	main
	call	exit

	.section .bss
	.balign	4
__blob:
	.word	0
