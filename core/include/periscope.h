/* C interface to the Periscope core. All strings are UTF-8. */
#ifndef PERISCOPE_H
#define PERISCOPE_H

#include <stddef.h>
#include <stdint.h>

typedef struct PsFolder PsFolder;
typedef struct PsLoader PsLoader;
typedef struct PsImage PsImage;

/* Lists the media next to `path` (a file or folder). NULL if it cannot be read. */
PsFolder *ps_folder_open(const char *path);
/* sort: 0 = name, 1 = date changed, 2 = size. */
PsFolder *ps_folder_open_sorted(const char *path, int32_t sort, int32_t descending);
size_t ps_folder_count(const PsFolder *folder);
size_t ps_folder_index(const PsFolder *folder);
/* Valid until the folder is freed. */
const char *ps_folder_path(const PsFolder *folder, size_t i);
void ps_folder_free(PsFolder *folder);

/* 0 = not media, 1 = image, 2 = video. */
int32_t ps_kind(const char *path);

/* bgra != 0 gives BGRA pixels, otherwise RGBA. Alpha is premultiplied. */
PsLoader *ps_loader_new(int32_t bgra);
void ps_loader_free(PsLoader *loader);
/* Blocks. status: 0 = ok, 1 = use the platform decoder, 2 = failed. */
PsImage *ps_loader_load(const PsLoader *loader, const char *path, int32_t *status);
void ps_loader_prefetch(const PsLoader *loader, const char *const *paths, size_t count);

/* A cached small picture, `max` pixels on its long side. Status as for load. */
PsImage *ps_loader_thumbnail(const PsLoader *loader, const char *path, uint32_t max,
                             int32_t *status);
/* 1 if ps_loader_load would return at once. */
int32_t ps_loader_is_cached(const PsLoader *loader, const char *path);
/* The camera's own preview, to show while the full file decodes. May be NULL. */
PsImage *ps_loader_preview(const PsLoader *loader, const char *path);

/* File details as lines of "label<TAB>value". Free with ps_string_free. */
char *ps_info(const char *path);
void ps_string_free(char *text);

/* Updates. package: 0 = deb, 1 = Linux tar, 2 = dmg, 3 = Windows setup, 4 = zip.
   status: 0 = up to date, 1 = returns "version\turl\tsize\tsha256", 2 = why not. */
char *ps_update_check(const char *current, int32_t package, int32_t *status);
/* status: 0 = returns the file's path, 2 = why not. progress returns 0 to stop. */
char *ps_update_download(const char *update, const char *folder,
                         int32_t (*progress)(void *context, uint64_t done, uint64_t total),
                         void *context, int32_t *status);

uint32_t ps_image_width(const PsImage *image);
uint32_t ps_image_height(const PsImage *image);
size_t ps_image_frame_count(const PsImage *image);
/* width * height * 4 bytes, valid until the image is freed. */
const uint8_t *ps_image_pixels(const PsImage *image, size_t frame);
uint32_t ps_image_delay_ms(const PsImage *image, size_t frame);
void ps_image_free(PsImage *image);

#endif
