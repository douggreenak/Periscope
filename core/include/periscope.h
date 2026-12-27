/* C interface to the Periscope core. All strings are UTF-8. */
#ifndef PERISCOPE_H
#define PERISCOPE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

typedef struct PsFolder PsFolder;
typedef struct PsLoader PsLoader;
typedef struct PsImage PsImage;

/* Lists the folders and files next to `path` (a file or folder). NULL if it
   cannot be read. */
PsFolder *ps_folder_open(const char *path);
/* sort: 0 = name, 1 = date changed, 2 = size. */
PsFolder *ps_folder_open_sorted(const char *path, int32_t sort, int32_t descending,
                                int32_t media_only);
/* Whether folders opened from now on list hidden files. */
void ps_show_hidden(int32_t show);
/* Groups of file types, a line each: a name, then extensions, tabs between.
 * Free with ps_string_free. */
char *ps_type_groups(void);
size_t ps_folder_count(const PsFolder *folder);
size_t ps_folder_index(const PsFolder *folder);
/* Valid until the folder is freed. */
const char *ps_folder_path(const PsFolder *folder, size_t i);
void ps_folder_free(PsFolder *folder);

/* 1 = picture, 2 = video, 3 = audio, 4 = text, 5 = folder; 0 = bad path. */
int32_t ps_kind(const char *path);
/* What to show for kind 4 or 5. Blocks. Free with ps_string_free. */
char *ps_text(const char *path);

/* A spreadsheet as a grid. NULL if the file is not one that can be read.
 * Blocks while opening. */
typedef struct PsTable PsTable;
PsTable *ps_table_open(const char *path);
void ps_table_free(PsTable *table);
size_t ps_table_sheets(const PsTable *table);
/* Empty where sheets have no names. Free with ps_string_free. */
char *ps_table_name(const PsTable *table, size_t sheet);
size_t ps_table_rows(const PsTable *table, size_t sheet);
size_t ps_table_columns(const PsTable *table, size_t sheet);
int32_t ps_table_cut(const PsTable *table, size_t sheet);
/* In characters. */
uint32_t ps_table_width(const PsTable *table, size_t sheet, size_t column);
/* Cells with tabs between; numbers and dates led by the byte 1. Free with
 * ps_string_free. */
char *ps_table_row(const PsTable *table, size_t sheet, size_t row);
/* A document set out, as RTF, or NULL if the file is not one. Blocks. Free
 * with ps_string_free. */
char *ps_document_rtf(const char *path, int32_t dark);

/* A 3D model or PDF held open. NULL if it is neither or is damaged. One thread
   at a time. */
typedef struct PsScene PsScene;
/* Whether the file is one that ps_scene_open reads. */
int32_t ps_scene_is_for(const char *path);
PsScene *ps_scene_open(const char *path);
void ps_scene_free(PsScene *scene);
/* Pages in a PDF; 0 for a model. */
size_t ps_scene_pages(const PsScene *scene);
/* A PDF page, `long_side` pixels on its long side. */
PsImage *ps_scene_page(const PsScene *scene, size_t index, uint32_t long_side, int32_t bgra);
/* A model turned by yaw and pitch (radians), transparent around it; zoom 1 fits. */
PsImage *ps_scene_view(const PsScene *scene, float yaw, float pitch, float zoom,
                       uint32_t width, uint32_t height, int32_t bgra);

/* bgra != 0 gives BGRA pixels, otherwise RGBA. Alpha is premultiplied. */
PsLoader *ps_loader_new(int32_t bgra);
void ps_loader_free(PsLoader *loader);
/* Blocks. status: 0 = ok, 1 = use the platform decoder, 2 = failed. */
PsImage *ps_loader_load(const PsLoader *loader, const char *path, int32_t *status);
void ps_loader_prefetch(const PsLoader *loader, const char *const *paths, size_t count);

/* A cached small picture, `max` pixels on its long side. Status as for load. */
PsImage *ps_loader_thumbnail(const PsLoader *loader, const char *path, uint32_t max,
                             int32_t *status);
/* Flipping through: screen-sized pictures, made ahead on several threads.
   complete = 1 means there is nothing more to load. */
/* Ready now, or NULL. */
PsImage *ps_loader_quick_ready(const PsLoader *loader, const char *path, int32_t *complete);
/* Made if need be; blocks. Status as for load. */
PsImage *ps_loader_quick(const PsLoader *loader, const char *path, int32_t *status,
                         int32_t *complete);
void ps_loader_rest(const PsLoader *loader); /* lets go of every picture kept */
void ps_loader_read_ahead(const PsLoader *loader, const char *const *paths, size_t count);
/* A decoder for what the core cannot read: return ps_image_new(...) or NULL.
   Called on the core's threads. */
void ps_loader_set_fallback(const PsLoader *loader,
                            PsImage *(*fallback)(const char *path, uint32_t max));
/* width * height * 4 bytes of premultiplied pixels in the loader's order; copied. */
PsImage *ps_image_new(uint32_t width, uint32_t height, const uint8_t *pixels);

/* Why a file that failed to load is not shown, as a sentence for the user. Free
   with ps_string_free. */
char *ps_explain(const char *path);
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

/* Exporting. The formats a file can be saved in, as lines of
   "id<TAB>name<TAB>bytes to download first"; empty if none. Blocks a little. */
char *ps_export_targets(const char *path);
/* Saves `path` in `folder` as the format `id`, without replacing anything.
   status: 0 = returns the new file's path (a folder if there are several files),
   2 = why not. progress is out of 1000 and returns 0 to stop. Blocks. */
char *ps_export(const PsLoader *loader, const char *path, const char *id, const char *folder,
                int32_t (*progress)(void *context, uint64_t done, uint64_t total),
                void *context, int32_t *status);
/* A copy, kept in the cache, of a video or sound that the system cannot play
   itself. Status and progress as for ps_export. Blocks. */
char *ps_playable(const char *path,
                  int32_t (*progress)(void *context, uint64_t done, uint64_t total),
                  void *context, int32_t *status);
int64_t ps_playable_download(void); /* bytes to download first; -1 = cannot */
/* How many are under way, and a way to stop them all before the app closes. */
size_t ps_exporting(const PsLoader *loader);
void ps_export_stop(const PsLoader *loader);

uint32_t ps_image_width(const PsImage *image);
uint32_t ps_image_height(const PsImage *image);
size_t ps_image_frame_count(const PsImage *image);
/* width * height * 4 bytes, valid until the image is freed. */
const uint8_t *ps_image_pixels(const PsImage *image, size_t frame);
uint32_t ps_image_delay_ms(const PsImage *image, size_t frame);
void ps_image_free(PsImage *image);

#endif

/* Editing. An editor changes only the words or cells asked for and carries the
 * rest of the file, macros and all, over untouched. Nothing is written until
 * ps_edit_save, which keeps a copy of the file as it was. Strings returned are
 * freed with ps_string_free. */
typedef struct PsEditor PsEditor;
bool ps_editable(const char *path);
PsEditor *ps_edit_open(const char *path, char **error);
void ps_edit_free(PsEditor *editor);
/* 0 text, 1 spreadsheet, 2 paragraphs. */
uint32_t ps_edit_kind(const PsEditor *editor);
bool ps_edit_dirty(const PsEditor *editor);
char *ps_edit_note(const PsEditor *editor);
char *ps_edit_text(const PsEditor *editor);
/* For a document the text is a line to a paragraph, with breaks inside one as
 * U+2028. Null if taken; else why not. */
char *ps_edit_set_text(PsEditor *editor, const char *text);
/* Where ok comes back false, the string says why. */
char *ps_edit_cell(PsEditor *editor, const char *sheet, size_t row, size_t column, bool *ok);
char *ps_edit_set_cell(PsEditor *editor, const char *sheet, size_t row, size_t column,
                       const char *text, bool *ok);
size_t ps_edit_paragraphs(const PsEditor *editor);
char *ps_edit_paragraph(const PsEditor *editor, size_t i);
uint8_t ps_edit_heading(const PsEditor *editor, size_t i);
/* Null if the paragraph can be changed. */
char *ps_edit_locked(const PsEditor *editor, size_t i);
char *ps_edit_set_paragraph(PsEditor *editor, size_t i, const char *text);
/* Null when saved. */
char *ps_edit_save(PsEditor *editor);
