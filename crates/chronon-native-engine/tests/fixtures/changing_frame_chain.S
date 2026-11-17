.text
.type checkpoint,@function
checkpoint:
    push %rbp
    mov %rsp,%rbp
    int3
    leave
    ret
.size checkpoint,.-checkpoint

// Both paths preserve the callee-saved RBP and use the same stack depth.
// Without CFI, the zero RBP makes a short frame-pointer unwind look complete.
.globl changing_frame_chain
.type changing_frame_chain,@function
changing_frame_chain:
    push %rbp
    test %edi,%edi
    jz 1f
    xor %ebp,%ebp
1:  call checkpoint
    pop %rbp
    ret
.size changing_frame_chain,.-changing_frame_chain
.section .note.GNU-stack,"",@progbits
