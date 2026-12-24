/* SPDX-License-Identifier: GPL-3.0-or-later
 *
 * The kernel is loaded at the bottom of the DDR3 by the FPGA's boot ROM. The
 * heap runs from _end to __heap_end, below the 16 MiB kept for frame buffers.
 * The boot, trap and double-fault stacks are in the fabric block RAM: above
 * every task's stack, which the hardware stack guard relies on.
 */
OUTPUT_ARCH(riscv)
ENTRY(_start)

MEMORY
{
	ddr3 (rwx) : ORIGIN = 0x40000000, LENGTH = 1024M - 16M
	ram (rw)   : ORIGIN = 0x7fff0000, LENGTH = 64K
}

SECTIONS
{
	.text : {
		__text_start = .;
		KEEP(*(.text.start)) *(.text .text.*)
		__text_end = .;
	} > ddr3
	.rodata : ALIGN(16) { *(.rodata .rodata.*) *(.srodata .srodata.*) } > ddr3
	.data : ALIGN(16) {
		__data_start = .;
		*(.data .data.*)
		__global_pointer$ = . + 0x800;
		*(.sdata .sdata.*)
		. = ALIGN(4);
		__data_end = .;
	} > ddr3
	.bss (NOLOAD) : ALIGN(16) {
		__bss_start = .;
		*(.sbss .sbss.*) *(.bss .bss.*) *(COMMON)
		. = ALIGN(16);
		__data_copy = .;	/* .data as it was loaded */
		. += SIZEOF(.data);
		. = ALIGN(16);
		__bss_end = .;
	} > ddr3
	_end = .;
	__heap_end = ORIGIN(ddr3) + LENGTH(ddr3);
	__fault_stack_top = ORIGIN(ram) + 4K;
	__trap_stack_top = ORIGIN(ram) + 28K;
	__stack_top = ORIGIN(ram) + LENGTH(ram);

	/DISCARD/ : { *(.eh_frame .eh_frame_hdr) }
}
