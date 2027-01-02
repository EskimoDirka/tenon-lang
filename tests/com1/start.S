# Test harness, no part of Tenon: brings an emulated PC into 64-bit mode and calls `main` in main.c.
# QEMU loads it as a multiboot kernel, in 32-bit mode without paging.
	.section .boot, "ax"
	.align 4
	.long 0x1badb002, 0, -0x1badb002
	.code32
	.globl _start
_start:
	mov $stack_top, %esp
	# The first 2 MiB mapped to themselves.
	movl $pdpt + 3, pml4
	movl $pd + 3, pdpt
	movl $0x83, pd
	mov $pml4, %eax
	mov %eax, %cr3
	mov %cr4, %eax
	or $0x20, %eax
	mov %eax, %cr4
	mov $0xc0000080, %ecx
	rdmsr
	or $0x100, %eax
	wrmsr
	mov %cr0, %eax
	or $0x80000000, %eax
	mov %eax, %cr0
	lgdt gdt_at
	ljmp $8, $long_mode
	.code64
long_mode:
	xor %eax, %eax
	mov %eax, %ds
	mov %eax, %es
	mov %eax, %ss
	call main
	# QEMU ends with exit status 2 * al + 1.
	mov $0xf4, %edx
	out %al, %dx
1:	hlt
	jmp 1b
	.align 8
gdt:	.quad 0, 0x00209a0000000000
gdt_at:	.word . - gdt - 1
	.long gdt
	.bss
	.align 4096
pml4:	.skip 4096
pdpt:	.skip 4096
pd:	.skip 4096
	.skip 16384
stack_top:
	.section .note.GNU-stack, "", @progbits
