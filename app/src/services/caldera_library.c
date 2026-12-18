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

bool sl_caldera_parse_settings(const char *text, size_t size, sl_caldera_settings *out) {
    sl_caldera_settings v = {0};
    bool have_rev = false;
    size_t i = 0;
    while (i < size) {
        char line[64];
        size_t n = 0;
        while (i < size && text[i] != '\n') {
            if (n + 1 < sizeof(line))
                line[n++] = text[i];
            ++i;
        }
        ++i;
        line[n] = 0;
        char *eq = strchr(line, '=');
        if (!eq)
            continue;
        *eq = 0;
        long value = strtol(eq + 1, NULL, 10);
        if (!strcmp(line, "rev")) {
            v.rev = (uint32_t)value;
            have_rev = true;
        } else if (!strcmp(line, "quality"))
            v.quality = (uint32_t)value;
        else if (!strcmp(line, "bitrate"))
            v.bitrate_kbps = (uint32_t)(int32_t)value; /* -1 = automático */
        else if (!strcmp(line, "fec"))
            v.fec = value != 0;
        else if (!strcmp(line, "resolution"))
            v.resolution = (uint32_t)value;
    }
    if (!have_rev)
        return false;
    *out = v;
    return true;
}

bool sl_caldera_parse_config(const char *text, size_t size, sl_caldera_config *out) {
    sl_caldera_config v = {.wowlan = -1};
    size_t i = 0;
    int seen = 0;
    while (i < size) {
        char line[64];
        size_t n = 0;
        while (i < size && text[i] != '\n') {
            if (n + 1 < sizeof(line))
                line[n++] = text[i];
            ++i;
        }
        ++i;
        line[n] = 0;
        char *eq = strchr(line, '=');
        if (!eq)
            continue;
        *eq = 0;
        long value = strtol(eq + 1, NULL, 10);
        ++seen;
        if (!strcmp(line, "close"))
            v.close = value != 0;
        else if (!strcmp(line, "grace"))
            v.grace = (uint32_t)value;
        else if (!strcmp(line, "width"))
            v.width = (uint32_t)value;
        else if (!strcmp(line, "height"))
            v.height = (uint32_t)value;
        else if (!strcmp(line, "hz"))
            v.hz = (uint32_t)value;
        else if (!strcmp(line, "fps"))
            v.fps = value != 0;
        else if (!strcmp(line, "preparing"))
            v.preparing = value != 0;
        else if (!strcmp(line, "wowlan"))
            v.wowlan = (int)value;
        else
            --seen;
    }
    if (seen < 3)
        return false;
    v.valid = true;
    *out = v;
    return true;
}
