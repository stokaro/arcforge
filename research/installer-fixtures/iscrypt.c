/* ARC4 with the three functions that ISCC up to 6.3 calls for encryption.
   Inno Setup had them in a separate download, ISCrypt.dll. This is our own
   code for test installers, written from the public description of ARC4:

   i686-w64-mingw32-gcc -O2 -nostdlib -shared -Wl,--kill-at,-e,0 \
       -o ISCrypt.dll iscrypt.c */

struct state { unsigned char box[256], x, y; };

#define FUNCTION __declspec(dllexport) __stdcall

int FUNCTION ISCryptGetVersion(void) { return 1; }

void FUNCTION ArcFourInit(struct state *s, const unsigned char *key, unsigned length)
{
    unsigned i, j = 0;
    for (i = 0; i < 256; i++)
        s->box[i] = (unsigned char)i;
    for (i = 0; i < 256; i++) {
        unsigned char old = s->box[i];
        j = (j + old + key[i % length]) & 255;
        s->box[i] = s->box[j];
        s->box[j] = old;
    }
    s->x = s->y = 0;
}

/* Without buffers the bytes of the stream are passed over. */
void FUNCTION ArcFourCrypt(struct state *s, const unsigned char *in, unsigned char *out,
                           unsigned length)
{
    unsigned i;
    for (i = 0; i < length; i++) {
        unsigned char a = s->box[++s->x], b;
        s->y += a;
        b = s->box[s->y];
        s->box[s->x] = b;
        s->box[s->y] = a;
        if (out)
            out[i] = in[i] ^ s->box[(unsigned char)(a + b)];
    }
}
