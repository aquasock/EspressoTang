/* SPDX-License-Identifier: GPL-3.0-or-later
 *
 * A program is one segment linked at 0, loaded and relocated as a whole.
 */
OUTPUT_ARCH(riscv)
ENTRY(_start)

PHDRS
{
	image PT_LOAD FLAGS(7);
	dynamic PT_DYNAMIC FLAGS(6);
}

SECTIONS
{
	. = 0;
	.text : { *(.text .text.*) } :image
	.rodata : ALIGN(16) { *(.rodata .rodata.* .srodata .srodata.*) } :image
	.rela.dyn : ALIGN(4) { *(.rela.*) } :image
	.dynamic : ALIGN(4) { *(.dynamic) } :image :dynamic
	.dynsym : { *(.dynsym) } :image
	.dynstr : { *(.dynstr) } :image
	.hash : { *(.hash) } :image
	.gnu.hash : { *(.gnu.hash) } :image
	.got : ALIGN(4) { *(.got .got.*) } :image
	.data : ALIGN(16) { *(.data .data.* .sdata .sdata.*) } :image
	.bss (NOLOAD) : ALIGN(16) { *(.sbss .sbss.* .bss .bss.*) *(COMMON) } :image

	/DISCARD/ : { *(.eh_frame .eh_frame_hdr .comment .riscv.attributes) }
}
