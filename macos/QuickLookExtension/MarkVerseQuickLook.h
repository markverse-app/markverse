#ifndef MARKVERSE_QUICKLOOK_H
#define MARKVERSE_QUICKLOOK_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

int32_t markverse_ql_render_html(
    const uint8_t *title_ptr,
    size_t title_len,
    const uint8_t *md_ptr,
    size_t md_len,
    const uint8_t *base_dir_ptr,
    size_t base_dir_len,
    uint8_t dark,
    uint8_t **out_ptr,
    size_t *out_len
);

int32_t markverse_ql_render_html_localized(
    const uint8_t *title_ptr,
    size_t title_len,
    const uint8_t *md_ptr,
    size_t md_len,
    const uint8_t *base_dir_ptr,
    size_t base_dir_len,
    const uint8_t *lang_ptr,
    size_t lang_len,
    uint8_t dark,
    uint8_t **out_ptr,
    size_t *out_len
);

void markverse_ql_free_buffer(uint8_t *ptr, size_t len);

#ifdef __cplusplus
}
#endif

#endif
