#include "caldera_library.h"
#include <stdlib.h>
#include <string.h>

/* Una línea: appid \t instalado \t última_vez \t minutos \t nombre \n */
int sl_caldera_parse(const char *tsv, size_t size, sl_caldera_game *out, int capacity) {
    int count = 0;
    size_t pos = 0;
    while (pos < size && count < capacity) {
        size_t end = pos;
        while (end < size && tsv[end] != '\n')
            ++end;
        const char *field[5] = {0};
        size_t length[5] = {0};
        int n = 0;
        size_t start = pos;
        for (size_t i = pos; i <= end && n < 5; ++i) {
            if (i == end || (tsv[i] == '\t' && n < 4)) {
                field[n] = tsv + start;
                length[n] = i - start;
                ++n;
                start = i + 1;
            }
        }
        pos = end + 1;
        if (n != 5 || !length[0] || !length[4])
            continue;
        char number[16];
        uint32_t values[4];
        bool ok = true;
        for (int k = 0; k < 4 && ok; ++k) {
            if (length[k] >= sizeof(number)) {
                ok = false;
                break;
            }
            memcpy(number, field[k], length[k]);
            number[length[k]] = 0;
            char *stop = NULL;
            unsigned long v = strtoul(number, &stop, 10);
            ok = stop && !*stop && v <= 0xffffffffUL;
            values[k] = (uint32_t)v;
        }
        if (!ok || !values[0])
            continue;
        sl_caldera_game *g = &out[count++];
        memset(g, 0, sizeof(*g));
        g->appid = values[0];
        g->installed = values[1] != 0;
        g->last_played = values[2];
        g->minutes = values[3];
        size_t copy = length[4] < sizeof(g->name) - 1 ? length[4] : sizeof(g->name) - 1;
        /* No cortar un carácter UTF-8 a la mitad. */
        while (copy && copy < length[4] && ((unsigned char)field[4][copy] & 0xc0) == 0x80)
            --copy;
        memcpy(g->name, field[4], copy);
        g->name[copy] = 0;
    }
    return count;
}
