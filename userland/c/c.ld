/* SPDX-License-Identifier: GPL-2.0-or-later
 *
 * A C program: one segment linked at 0, loaded and relocated as a whole, as
 * the kernel's loader (kernel/src/fs/elf.rs) takes them.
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
	.text : { *(.text.start) *(.text .text.*) } :image
	.rodata : ALIGN(16) { *(.rodata .rodata.*) *(.srodata .srodata.*) } :image
	.init_array : ALIGN(4) {
		__preinit_array_start = .;
		KEEP(*(.preinit_array))
		__preinit_array_end = .;
		__init_array_start = .;
		KEEP(*(SORT_BY_INIT_PRIORITY(.init_array.*)))
		KEEP(*(.init_array))
		__init_array_end = .;
		__fini_array_start = .;
		KEEP(*(SORT_BY_INIT_PRIORITY(.fini_array.*)))
		KEEP(*(.fini_array))
		__fini_array_end = .;
	} :image
	.rela.dyn : ALIGN(4) { *(.rela.*) } :image
	.dynamic : ALIGN(4) { *(.dynamic) } :image :dynamic
	.dynsym : { *(.dynsym) } :image
	.dynstr : { *(.dynstr) } :image
	.hash : { *(.hash) } :image
	.gnu.hash : { *(.gnu.hash) } :image
	.got : ALIGN(4) { *(.got .got.*) *(.plt .plt.* .iplt) } :image
	.data : ALIGN(16) { *(.data .data.*) *(.sdata .sdata.*) } :image
	.bss (NOLOAD) : ALIGN(16) { *(.sbss .sbss.*) *(.bss .bss.*) *(COMMON) } :image

	/* Nothing sets tp up. */
	.tdata : { *(.tdata .tdata.* .tbss .tbss.*) }
	ASSERT(SIZEOF(.tdata) == 0, "thread-local data is not supported")

	.shstrtab 0 : { *(.shstrtab) }

	/DISCARD/ : { *(.eh_frame .eh_frame_hdr .comment .riscv.attributes .note .note.*) }
}
