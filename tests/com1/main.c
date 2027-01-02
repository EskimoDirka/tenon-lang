/* Test harness, no part of Tenon. Sends bytes through `programs/com1.tn` on an emulated PC; the
   script compares what QEMU received. Returns how many of the claims below did not hold. */
#include "com1.h"

static const uint8_t text[] = "Tenon says hello.\n";

int main(void)
{
    static uint8_t all[256];
    int wrong = 0;
    com1_start();
    wrong += com1_send(text, 18, 1000000) != 18;
    /* Every byte value, more than the 16 that fit in the chip's buffer. */
    for (int i = 0; i < 256; i++) all[i] = i;
    wrong += com1_send(all, 256, 100000000) != 256;
    /* Nothing to send, and no tries: nothing may arrive. */
    wrong += com1_send(text, 0, 1000) != 0;
    wrong += com1_send(text, 18, 0) != 0;
    /* One try sends one byte at most. */
    wrong += com1_send(text, 18, 1) > 1;
    return wrong;
}
