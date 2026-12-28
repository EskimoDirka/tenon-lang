; nasm -f bin trampoline.asm, then paste the bytes into native.py
bits 64
push rbx
push rbp
push r12
push r13
push r14
push r15
sub rsp,8
mov [rsp],rsi
mov r11,rdi
mov rdi,[r11]
mov rsi,[r11+8]
mov rdx,[r11+16]
mov rcx,[r11+24]
mov r8,[r11+32]
mov r9,[r11+40]
mov rax,0x3c3c3c3c3c3c3c3c
mov r10,0x6b6b6b6b6b6b6b6b
lea r11,[r10+r10]
lea rbx,[rax+r10+1]
lea rbp,[rax+r10*2+3]
call [rsp]
cld
add rsp,8
pop r15
pop r14
pop r13
pop r12
pop rbp
pop rbx
ret
