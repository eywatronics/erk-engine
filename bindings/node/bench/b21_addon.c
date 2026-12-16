/* b21_addon.c: the smallest Node-API addon over erk.h that builds B1's
 * page, for B21 (M6 plan, decision 5: the addon's call cost against
 * koffi's, measured before the binding is written). Not the binding: the
 * functions b21.mjs calls, with the binding's conventions (node ids as
 * BigInt, the app as an external, a failed call throws an Error whose
 * code is the status).
 *
 * Built against node-api-headers (MIT), linked to erk_ffi; see b21.mjs. */

#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include <node_api.h>

#include <erk.h>

#define MAX_ARGS 4

/* Text from JS: UTF-8 in a buffer of the call's, a small one on the stack. */
typedef struct {
  char small[256];
  char *data;
  size_t len;
} Text;

static int text_from(napi_env env, napi_value value, Text *text) {
  size_t len = 0;
  text->data = text->small;
  if (napi_get_value_string_utf8(env, value, text->small, sizeof text->small, &len) != napi_ok) {
    napi_throw_type_error(env, NULL, "expected a string");
    return 0;
  }
  if (len + 1 >= sizeof text->small) {
    /* It may not have fit: ask its length, then read it whole. */
    napi_get_value_string_utf8(env, value, NULL, 0, &len);
    text->data = malloc(len + 1);
    if (!text->data) {
      napi_throw_error(env, NULL, "out of memory");
      return 0;
    }
    napi_get_value_string_utf8(env, value, text->data, len + 1, &len);
  }
  text->len = len;
  return 1;
}

static void text_free(Text *text) {
  if (text->data != text->small) {
    free(text->data);
  }
}

static ErkStr str_of(const Text *text) {
  ErkStr s = {text->data, text->len};
  return s;
}

static napi_value fail(napi_env env, ErkStatus status, const char *function) {
  char code[16];
  snprintf(code, sizeof code, "%d", (int)status);
  napi_throw_error(env, code, function);
  return NULL;
}

static int args(napi_env env, napi_callback_info info, size_t want, napi_value *argv) {
  size_t argc = MAX_ARGS;
  if (napi_get_cb_info(env, info, &argc, argv, NULL, NULL) != napi_ok || argc < want) {
    napi_throw_type_error(env, NULL, "too few arguments");
    return 0;
  }
  return 1;
}

static int app_of(napi_env env, napi_value value, ErkApp **app) {
  void *data = NULL;
  if (napi_get_value_external(env, value, &data) != napi_ok || !data) {
    napi_throw_type_error(env, NULL, "expected an app");
    return 0;
  }
  *app = data;
  return 1;
}

static int id_of(napi_env env, napi_value value, ErkNodeId *id) {
  bool lossless = false;
  uint64_t out = 0;
  if (napi_get_value_bigint_uint64(env, value, &out, &lossless) != napi_ok || !lossless) {
    napi_throw_type_error(env, NULL, "expected a node id (BigInt)");
    return 0;
  }
  *id = out;
  return 1;
}

static napi_value id_value(napi_env env, ErkNodeId id) {
  napi_value out = NULL;
  napi_create_bigint_uint64(env, id, &out);
  return out;
}

static napi_value undefined(napi_env env) {
  napi_value out = NULL;
  napi_get_undefined(env, &out);
  return out;
}

/* create(width, height, flags) */
static napi_value create(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  uint32_t width = 0, height = 0, flags = 0;
  if (!args(env, info, 3, argv)) {
    return NULL;
  }
  napi_get_value_uint32(env, argv[0], &width);
  napi_get_value_uint32(env, argv[1], &height);
  napi_get_value_uint32(env, argv[2], &flags);
  ErkConfig config;
  memset(&config, 0, sizeof config);
  config.struct_size = sizeof config;
  config.width = width;
  config.height = height;
  config.flags = flags;
  ErkApp *app = NULL;
  ErkStatus status = erk_app_create(&config, &app);
  if (status != ERK_OK) {
    return fail(env, status, "erk_app_create");
  }
  napi_value out = NULL;
  napi_create_external(env, app, NULL, NULL, &out);
  return out;
}

/* destroy(app) */
static napi_value destroy(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  ErkApp *app;
  if (!args(env, info, 1, argv) || !app_of(env, argv[0], &app)) {
    return NULL;
  }
  ErkStatus status = erk_app_destroy(app);
  return status == ERK_OK ? undefined(env) : fail(env, status, "erk_app_destroy");
}

/* loadHtml(app, html) */
static napi_value load_html(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  ErkApp *app;
  Text html;
  if (!args(env, info, 2, argv) || !app_of(env, argv[0], &app) || !text_from(env, argv[1], &html)) {
    return NULL;
  }
  ErkStatus status = erk_load_html(app, str_of(&html));
  text_free(&html);
  return status == ERK_OK ? undefined(env) : fail(env, status, "erk_load_html");
}

/* query(app, selector): the first match's id, 0n for none. */
static napi_value query(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  ErkApp *app;
  Text selector;
  if (!args(env, info, 2, argv) || !app_of(env, argv[0], &app) ||
      !text_from(env, argv[1], &selector)) {
    return NULL;
  }
  ErkNodeId out = ERK_NODE_NONE;
  ErkStatus status = erk_query(app, ERK_NODE_NONE, str_of(&selector), &out);
  text_free(&selector);
  return status == ERK_OK ? id_value(env, out) : fail(env, status, "erk_query");
}

/* count(app, selector): how many elements match. */
static napi_value count(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  ErkApp *app;
  Text selector;
  if (!args(env, info, 2, argv) || !app_of(env, argv[0], &app) ||
      !text_from(env, argv[1], &selector)) {
    return NULL;
  }
  size_t len = 0;
  ErkStatus status = erk_query_all(app, ERK_NODE_NONE, str_of(&selector), NULL, 0, &len);
  text_free(&selector);
  if (status != ERK_OK && status != ERK_ERR_BUFFER_TOO_SMALL) {
    return fail(env, status, "erk_query_all");
  }
  napi_value out = NULL;
  napi_create_double(env, (double)len, &out);
  return out;
}

/* text(app, node) */
static napi_value node_text(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  ErkApp *app;
  ErkNodeId node;
  if (!args(env, info, 2, argv) || !app_of(env, argv[0], &app) || !id_of(env, argv[1], &node)) {
    return NULL;
  }
  char small[256];
  size_t len = 0;
  ErkStatus status = erk_node_text(app, node, small, sizeof small, &len);
  char *data = small;
  if (status == ERK_ERR_BUFFER_TOO_SMALL) {
    data = malloc(len);
    if (!data) {
      napi_throw_error(env, NULL, "out of memory");
      return NULL;
    }
    status = erk_node_text(app, node, data, len, &len);
  }
  napi_value out = NULL;
  if (status == ERK_OK) {
    napi_create_string_utf8(env, data, len, &out);
  }
  if (data != small) {
    free(data);
  }
  return status == ERK_OK ? out : fail(env, status, "erk_node_text");
}

/* createElement(app, tag) */
static napi_value create_element(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  ErkApp *app;
  Text tag;
  if (!args(env, info, 2, argv) || !app_of(env, argv[0], &app) || !text_from(env, argv[1], &tag)) {
    return NULL;
  }
  ErkNodeId out = ERK_NODE_NONE;
  ErkStatus status = erk_node_create(app, str_of(&tag), &out);
  text_free(&tag);
  return status == ERK_OK ? id_value(env, out) : fail(env, status, "erk_node_create");
}

/* setText(app, node, text) */
static napi_value set_text(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  ErkApp *app;
  ErkNodeId node;
  Text text;
  if (!args(env, info, 3, argv) || !app_of(env, argv[0], &app) || !id_of(env, argv[1], &node) ||
      !text_from(env, argv[2], &text)) {
    return NULL;
  }
  ErkStatus status = erk_node_set_text(app, node, str_of(&text));
  text_free(&text);
  return status == ERK_OK ? undefined(env) : fail(env, status, "erk_node_set_text");
}

/* setAttr(app, node, name, value) */
static napi_value set_attr(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  ErkApp *app;
  ErkNodeId node;
  Text name, value;
  if (!args(env, info, 4, argv) || !app_of(env, argv[0], &app) || !id_of(env, argv[1], &node) ||
      !text_from(env, argv[2], &name)) {
    return NULL;
  }
  if (!text_from(env, argv[3], &value)) {
    text_free(&name);
    return NULL;
  }
  ErkStatus status = erk_node_set_attr(app, node, str_of(&name), str_of(&value));
  text_free(&name);
  text_free(&value);
  return status == ERK_OK ? undefined(env) : fail(env, status, "erk_node_set_attr");
}

/* append(app, parent, child) */
static napi_value append(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  ErkApp *app;
  ErkNodeId parent, child;
  if (!args(env, info, 3, argv) || !app_of(env, argv[0], &app) || !id_of(env, argv[1], &parent) ||
      !id_of(env, argv[2], &child)) {
    return NULL;
  }
  ErkStatus status = erk_node_append(app, parent, child);
  return status == ERK_OK ? undefined(env) : fail(env, status, "erk_node_append");
}

/* A mutation's text field: "" when absent. Copied into one arena per call. */
typedef struct {
  char *data;
  size_t len, cap;
} Arena;

static int arena_text(napi_env env, napi_value object, const char *field, Arena *arena,
                      size_t *offset, size_t *len) {
  napi_value value;
  napi_valuetype type;
  *offset = arena->len;
  *len = 0;
  if (napi_get_named_property(env, object, field, &value) != napi_ok ||
      napi_typeof(env, value, &type) != napi_ok || type == napi_undefined) {
    return 1;
  }
  size_t need = 0;
  if (napi_get_value_string_utf8(env, value, NULL, 0, &need) != napi_ok) {
    napi_throw_type_error(env, NULL, "a mutation's name and value are strings");
    return 0;
  }
  if (arena->len + need + 1 > arena->cap) {
    size_t cap = arena->cap ? arena->cap * 2 : 1 << 16;
    while (cap < arena->len + need + 1) {
      cap *= 2;
    }
    char *data = realloc(arena->data, cap);
    if (!data) {
      napi_throw_error(env, NULL, "out of memory");
      return 0;
    }
    arena->data = data;
    arena->cap = cap;
  }
  napi_get_value_string_utf8(env, value, arena->data + arena->len, need + 1, len);
  arena->len += *len;
  return 1;
}

static int id_field(napi_env env, napi_value object, const char *field, ErkNodeId *id) {
  napi_value value;
  napi_valuetype type;
  *id = ERK_NODE_NONE;
  if (napi_get_named_property(env, object, field, &value) != napi_ok ||
      napi_typeof(env, value, &type) != napi_ok || type == napi_undefined) {
    return 1;
  }
  return id_of(env, value, id);
}

/* apply(app, mutations): [{kind, node, parent, name, value}], ids BigInt. */
static napi_value apply(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  ErkApp *app;
  uint32_t length = 0;
  if (!args(env, info, 2, argv) || !app_of(env, argv[0], &app) ||
      napi_get_array_length(env, argv[1], &length) != napi_ok) {
    return NULL;
  }
  ErkMutation *batch = calloc(length ? length : 1, sizeof(ErkMutation));
  /* Offsets first: the arena moves as it grows. */
  size_t *spans = calloc(length ? length * 4 : 1, sizeof(size_t));
  Arena arena = {NULL, 0, 0};
  napi_value result = NULL;
  if (!batch || !spans) {
    napi_throw_error(env, NULL, "out of memory");
    goto done;
  }
  for (uint32_t i = 0; i < length; i++) {
    napi_value object, value;
    uint32_t kind = 0;
    if (napi_get_element(env, argv[1], i, &object) != napi_ok ||
        napi_get_named_property(env, object, "kind", &value) != napi_ok ||
        napi_get_value_uint32(env, value, &kind) != napi_ok) {
      napi_throw_type_error(env, NULL, "a mutation has a kind");
      goto done;
    }
    batch[i].struct_size = sizeof(ErkMutation);
    batch[i].kind = kind;
    if (!id_field(env, object, "node", &batch[i].node) ||
        !id_field(env, object, "parent", &batch[i].parent) ||
        !arena_text(env, object, "name", &arena, &spans[4 * i], &spans[4 * i + 1]) ||
        !arena_text(env, object, "value", &arena, &spans[4 * i + 2], &spans[4 * i + 3])) {
      goto done;
    }
  }
  for (uint32_t i = 0; i < length; i++) {
    batch[i].name.ptr = arena.data ? arena.data + spans[4 * i] : NULL;
    batch[i].name.len = spans[4 * i + 1];
    batch[i].value.ptr = arena.data ? arena.data + spans[4 * i + 2] : NULL;
    batch[i].value.len = spans[4 * i + 3];
  }
  ErkStatus status = erk_apply(app, batch, length, NULL, NULL);
  result = status == ERK_OK ? undefined(env) : fail(env, status, "erk_apply");
done:
  free(batch);
  free(spans);
  free(arena.data);
  return result;
}

static napi_value init(napi_env env, napi_value exports) {
  napi_property_descriptor functions[] = {
      {"create", NULL, create, NULL, NULL, NULL, napi_default, NULL},
      {"destroy", NULL, destroy, NULL, NULL, NULL, napi_default, NULL},
      {"loadHtml", NULL, load_html, NULL, NULL, NULL, napi_default, NULL},
      {"query", NULL, query, NULL, NULL, NULL, napi_default, NULL},
      {"count", NULL, count, NULL, NULL, NULL, napi_default, NULL},
      {"text", NULL, node_text, NULL, NULL, NULL, napi_default, NULL},
      {"createElement", NULL, create_element, NULL, NULL, NULL, napi_default, NULL},
      {"setText", NULL, set_text, NULL, NULL, NULL, napi_default, NULL},
      {"setAttr", NULL, set_attr, NULL, NULL, NULL, napi_default, NULL},
      {"append", NULL, append, NULL, NULL, NULL, napi_default, NULL},
      {"apply", NULL, apply, NULL, NULL, NULL, napi_default, NULL},
  };
  if (napi_define_properties(env, exports, sizeof functions / sizeof functions[0], functions) !=
      napi_ok) {
    return NULL;
  }
  return exports;
}

NAPI_MODULE(erk_b21, init)
