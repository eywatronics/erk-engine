/* The Node-API addon over erk.h (M6 plan, decision 5): every function of
 * erk.h, as close to it as JS allows, for lib/lowlevel.js. The object
 * layer (lib/index.js) is written in JS on top of it.
 *
 * Conventions:
 * - an app is an external tagged as this addon's, holding a Host;
 * - node ids, subscriptions and resource requests are BigInts (a node id's
 *   upper half is its generation: past 2^53); times and counts are
 *   Numbers, and a u64 argument takes either;
 * - a status other than ERK_OK throws the ErkError class lib/lowlevel.js
 *   hands in (setErrorClass), with the status and the C function's name;
 * - a JS function Erk calls back is held by a napi_ref in a Callback,
 *   which Erk's destroy releases (decision 5): the garbage collector never
 *   takes a function C still holds;
 * - a callback's exception does not cross into C (decision 7): it is kept,
 *   the window closes if one is running, and the call into Erk that ran
 *   the callback throws it when it returns.
 *
 * Built by build.mjs against node-api-headers, with -Wall -Wextra -Werror,
 * and on Linux under AddressSanitizer in CI. */

#define NAPI_VERSION 8

#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include <node_api.h>

#include <erk.h>

#define MAX_ARGS 6

/* The addon's state in one JS environment (a main thread, a worker). */
typedef struct {
  napi_ref error_class; /* ErkError, from setErrorClass */
  int64_t live;         /* Callbacks Erk holds: the test of decision 8 */
} Module;

/* An app, and what its callbacks need to reach JS. */
typedef struct Host Host;

/* A JS function, or two (the clipboard's), held for Erk. */
typedef struct {
  Host *host;
  napi_ref fn;
  napi_ref fn2;
  char *keep; /* The clipboard's last read: Erk copies it before the call
                 that asked returns, so it lives until the next. */
} Callback;

struct Host {
  ErkApp *app; /* NULL once destroyed */
  napi_env env;
  Module *module;
  napi_ref pending; /* The first exception a callback threw in this call. */
  int running;      /* Inside erk_app_run or erk_app_pump. */
  Callback *resource;
  Callback *log;
};

/* "erk-app!" and a version: tags the externals this addon made. */
static const napi_type_tag app_tag = {0x65726b2d61707021ULL, 0x0000000000000001ULL};

/* Failures of Node-API itself. */

/* A Node-API call failed: throw what it said, unless it already threw. */
static void napi_failed(napi_env env) {
  bool pending = false;
  napi_is_exception_pending(env, &pending);
  if (!pending) {
    const napi_extended_error_info *info = NULL;
    napi_get_last_error_info(env, &info);
    napi_throw_error(env, NULL,
                     info && info->error_message ? info->error_message
                                                 : "a Node-API call failed");
  }
}

/* In a function returning napi_value: throw and return NULL on failure. */
#define TRY(call)                                                              \
  do {                                                                         \
    if ((call) != napi_ok) {                                                   \
      napi_failed(env);                                                        \
      return NULL;                                                             \
    }                                                                          \
  } while (0)

/* In a helper returning int: 1 on success, 0 once it has thrown. */
#define TRY0(call)                                                             \
  do {                                                                         \
    if ((call) != napi_ok) {                                                   \
      napi_failed(env);                                                        \
      return 0;                                                                \
    }                                                                          \
  } while (0)

static Module *module_of(napi_env env) {
  void *data = NULL;
  napi_get_instance_data(env, &data);
  return data;
}

static napi_value undefined(napi_env env) {
  napi_value out = NULL;
  napi_get_undefined(env, &out);
  return out;
}

/* Errors. */

/* Throw ErkError(status, function); a plain Error before lowlevel.js has
 * handed the class in. Returns the error, or NULL if making it threw. */
static napi_value status_error(napi_env env, ErkStatus status, const char *function) {
  Module *module = module_of(env);
  napi_value ctor = NULL;
  if (module && module->error_class &&
      napi_get_reference_value(env, module->error_class, &ctor) == napi_ok && ctor) {
    napi_value argv[2], error = NULL;
    if (napi_create_int32(env, status, &argv[0]) != napi_ok ||
        napi_create_string_utf8(env, function, NAPI_AUTO_LENGTH, &argv[1]) != napi_ok ||
        napi_new_instance(env, ctor, 2, argv, &error) != napi_ok) {
      napi_failed(env);
      return NULL;
    }
    return error;
  }
  char message[96];
  napi_value text = NULL, error = NULL;
  snprintf(message, sizeof message, "%s: status %d", function, (int)status);
  if (napi_create_string_utf8(env, message, NAPI_AUTO_LENGTH, &text) != napi_ok ||
      napi_create_error(env, NULL, text, &error) != napi_ok) {
    napi_failed(env);
    return NULL;
  }
  return error;
}

/* Throw a callback's kept exception, if there is one: 1 if it threw. */
static int throw_pending(napi_env env, Host *host) {
  if (!host || !host->pending) {
    return 0;
  }
  napi_value error = NULL;
  napi_get_reference_value(env, host->pending, &error);
  napi_delete_reference(env, host->pending);
  host->pending = NULL;
  if (error) {
    napi_throw(env, error);
  } else {
    napi_throw_error(env, NULL, "a callback threw");
  }
  return 1;
}

/* After a call into Erk: a callback's exception first, then the status.
 * 1 when the call succeeded and nothing threw. */
static int done(napi_env env, Host *host, ErkStatus status, const char *function) {
  if (throw_pending(env, host)) {
    return 0;
  }
  if (status != ERK_OK) {
    napi_value error = status_error(env, status, function);
    if (error) {
      napi_throw(env, error);
    }
    return 0;
  }
  return 1;
}

/* Arguments. */

static int get_args(napi_env env, napi_callback_info info, size_t want, napi_value *argv,
                    void **data) {
  size_t argc = MAX_ARGS;
  TRY0(napi_get_cb_info(env, info, &argc, argv, NULL, data));
  if (argc < want) {
    napi_throw_type_error(env, NULL, "too few arguments");
    return 0;
  }
  for (size_t i = argc; i < MAX_ARGS; i++) {
    argv[i] = undefined(env);
  }
  return 1;
}

static int host_of(napi_env env, napi_value value, Host **host) {
  bool ours = false;
  void *data = NULL;
  napi_valuetype type = napi_undefined;
  TRY0(napi_typeof(env, value, &type));
  if (type == napi_external) {
    TRY0(napi_check_object_type_tag(env, value, &app_tag, &ours));
  }
  if (!ours) {
    napi_throw_type_error(env, NULL, "expected an app from appCreate");
    return 0;
  }
  TRY0(napi_get_value_external(env, value, &data));
  *host = data;
  if (!(*host)->app) {
    napi_throw_error(env, "ERR_ERK_DESTROYED", "the app is destroyed");
    return 0;
  }
  return 1;
}

/* A u64: a BigInt, or a Number that is a whole number from 0 to 2^53. */
static int u64_of(napi_env env, napi_value value, uint64_t *out) {
  napi_valuetype type = napi_undefined;
  TRY0(napi_typeof(env, value, &type));
  if (type == napi_bigint) {
    bool lossless = false;
    TRY0(napi_get_value_bigint_uint64(env, value, out, &lossless));
    if (lossless) {
      return 1;
    }
  } else if (type == napi_number) {
    double d = 0;
    TRY0(napi_get_value_double(env, value, &d));
    if (d >= 0 && d <= 9007199254740992.0 && d == (double)(uint64_t)d) {
      *out = (uint64_t)d;
      return 1;
    }
  }
  napi_throw_range_error(env, NULL, "expected a BigInt or a whole Number from 0 to 2^64 - 1");
  return 0;
}

static int u32_of(napi_env env, napi_value value, uint32_t *out) {
  double d = 0;
  if (napi_get_value_double(env, value, &d) != napi_ok || !(d >= 0 && d <= 4294967295.0) ||
      d != (double)(uint32_t)d) {
    napi_throw_range_error(env, NULL, "expected a whole Number from 0 to 2^32 - 1");
    return 0;
  }
  *out = (uint32_t)d;
  return 1;
}

static int size_of(napi_env env, napi_value value, size_t *out) {
  uint64_t wide = 0;
  if (!u64_of(env, value, &wide)) {
    return 0;
  }
  *out = (size_t)wide;
  return 1;
}

static int f64_of(napi_env env, napi_value value, double *out) {
  if (napi_get_value_double(env, value, out) != napi_ok) {
    napi_throw_type_error(env, NULL, "expected a Number");
    return 0;
  }
  return 1;
}

static int f32_of(napi_env env, napi_value value, float *out) {
  double d = 0;
  if (!f64_of(env, value, &d)) {
    return 0;
  }
  *out = (float)d;
  return 1;
}

/* An optional argument: undefined and null are "not given". */
static int given(napi_env env, napi_value value) {
  napi_valuetype type = napi_undefined;
  napi_typeof(env, value, &type);
  return type != napi_undefined && type != napi_null;
}

static int is_function(napi_env env, napi_value value) {
  napi_valuetype type = napi_undefined;
  napi_typeof(env, value, &type);
  if (type != napi_function) {
    napi_throw_type_error(env, NULL, "expected a function");
    return 0;
  }
  return 1;
}

/* Text from JS: UTF-8 in a buffer of the call's, a small one on the stack.
 * Erk copies every string it is given before the call returns. */
typedef struct {
  char small[256];
  char *data;
  size_t len;
} Text;

static int text_of(napi_env env, napi_value value, Text *text) {
  size_t len = 0;
  text->data = text->small;
  text->len = 0;
  if (napi_get_value_string_utf8(env, value, text->small, sizeof text->small, &len) != napi_ok) {
    napi_throw_type_error(env, NULL, "expected a string");
    return 0;
  }
  /* Node-API stops before a character that does not fit whole, up to four
   * bytes short of the buffer's end: then it may not have fit. Ask its
   * length, and read it whole. */
  if (len + 4 >= sizeof text->small) {
    TRY0(napi_get_value_string_utf8(env, value, NULL, 0, &len));
    text->data = malloc(len + 1);
    if (!text->data) {
      text->data = text->small;
      napi_throw_error(env, NULL, "out of memory");
      return 0;
    }
    if (napi_get_value_string_utf8(env, value, text->data, len + 1, &len) != napi_ok) {
      free(text->data);
      text->data = text->small;
      napi_failed(env);
      return 0;
    }
  }
  text->len = len;
  return 1;
}

static void text_free(Text *text) {
  if (text->data != text->small) {
    free(text->data);
  }
  text->data = text->small;
}

static ErkStr str_of(const Text *text) {
  ErkStr s = {text->data, text->len};
  return s;
}

/* Values out. */

static napi_value u64_value(napi_env env, uint64_t value) {
  napi_value out = NULL;
  TRY(napi_create_bigint_uint64(env, value, &out));
  return out;
}

static napi_value number(napi_env env, double value) {
  napi_value out = NULL;
  TRY(napi_create_double(env, value, &out));
  return out;
}

static napi_value boolean(napi_env env, int value) {
  napi_value out = NULL;
  TRY(napi_get_boolean(env, value != 0, &out));
  return out;
}

/* A string Erk lends: copied into JS. */
static napi_value lent(napi_env env, ErkStr s) {
  napi_value out = NULL;
  TRY(napi_create_string_utf8(env, s.ptr ? s.ptr : "", s.ptr ? s.len : 0, &out));
  return out;
}

static int set(napi_env env, napi_value object, const char *name, napi_value value) {
  if (!value) {
    return 0;
  }
  TRY0(napi_set_named_property(env, object, name, value));
  return 1;
}

static napi_value get(napi_env env, napi_value object, const char *name) {
  napi_value out = NULL;
  bool has = false;
  TRY(napi_has_named_property(env, object, name, &has));
  if (!has) {
    return undefined(env);
  }
  TRY(napi_get_named_property(env, object, name, &out));
  return out;
}

static napi_value float_array(napi_env env, const float *values, size_t count) {
  napi_value out = NULL;
  TRY(napi_create_array_with_length(env, count, &out));
  for (size_t i = 0; i < count; i++) {
    napi_value item = number(env, values[i]);
    if (!item) {
      return NULL;
    }
    TRY(napi_set_element(env, out, (uint32_t)i, item));
  }
  return out;
}

/* Callbacks. */

static Callback *callback_new(napi_env env, Host *host, napi_value fn, napi_value fn2) {
  Callback *cb = calloc(1, sizeof *cb);
  if (!cb) {
    napi_throw_error(env, NULL, "out of memory");
    return NULL;
  }
  cb->host = host;
  if (napi_create_reference(env, fn, 1, &cb->fn) != napi_ok ||
      (fn2 && napi_create_reference(env, fn2, 1, &cb->fn2) != napi_ok)) {
    if (cb->fn) {
      napi_delete_reference(env, cb->fn);
    }
    free(cb);
    napi_failed(env);
    return NULL;
  }
  host->module->live++;
  return cb;
}

/* Erk's destroy, or the end of a callback a failed call did not take. */
static void callback_free(void *user_data) {
  Callback *cb = user_data;
  if (!cb) {
    return;
  }
  napi_env env = cb->host->env;
  if (cb->fn) {
    napi_delete_reference(env, cb->fn);
  }
  if (cb->fn2) {
    napi_delete_reference(env, cb->fn2);
  }
  free(cb->keep);
  cb->host->module->live--;
  free(cb);
}

/* A callback threw: keep the first exception of the call, and close the
 * window if one is running, as decision 7 says. */
static void keep(Host *host) {
  napi_env env = host->env;
  bool pending = false;
  napi_value error = NULL;
  napi_is_exception_pending(env, &pending);
  if (!pending) {
    return;
  }
  napi_get_and_clear_last_exception(env, &error);
  if (!host->pending && error) {
    napi_create_reference(env, error, 1, &host->pending);
  }
  if (host->running && host->app) {
    erk_app_close(host->app);
  }
}

/* Call a held function; NULL when it threw, which keep() took. */
static napi_value call_js(Host *host, napi_ref fn, size_t argc, napi_value *argv) {
  napi_env env = host->env;
  napi_value function = NULL, recv = NULL, result = NULL;
  if (napi_get_reference_value(env, fn, &function) != napi_ok || !function) {
    return NULL;
  }
  napi_get_undefined(env, &recv);
  if (napi_call_function(env, recv, function, argc, argv, &result) != napi_ok) {
    keep(host);
    return NULL;
  }
  return result;
}

/* Making a callback's arguments failed: what it threw is the callback's. */
static void lost(Host *host) {
  keep(host);
}

static void on_event(void *user_data, ErkApp *app, const ErkEvent *event) {
  (void)app;
  Callback *cb = user_data;
  napi_env env = cb->host->env;
  napi_handle_scope scope = NULL;
  napi_value object = NULL;
  if (napi_open_handle_scope(env, &scope) != napi_ok) {
    return;
  }
  if (napi_create_object(env, &object) != napi_ok ||
      !set(env, object, "kind", number(env, event->kind)) ||
      !set(env, object, "phase", number(env, event->phase)) ||
      !set(env, object, "target", u64_value(env, event->target)) ||
      !set(env, object, "currentTarget", u64_value(env, event->current_target)) ||
      !set(env, object, "x", number(env, event->x)) ||
      !set(env, object, "y", number(env, event->y)) ||
      !set(env, object, "modifiers", number(env, event->modifiers)) ||
      !set(env, object, "text", lent(env, event->text)) ||
      !set(env, object, "key", number(env, event->key)) ||
      !set(env, object, "command", lent(env, event->command)) ||
      !set(env, object, "source", u64_value(env, event->source))) {
    lost(cb->host);
  } else {
    call_js(cb->host, cb->fn, 1, &object);
  }
  napi_close_handle_scope(env, scope);
}

static void on_post(void *user_data, ErkApp *app) {
  (void)app;
  Callback *cb = user_data;
  napi_handle_scope scope = NULL;
  if (napi_open_handle_scope(cb->host->env, &scope) != napi_ok) {
    return;
  }
  call_js(cb->host, cb->fn, 0, NULL);
  napi_close_handle_scope(cb->host->env, scope);
}

static void on_resource(void *user_data, ErkApp *app, uint64_t request, uint32_t kind,
                        ErkStr url) {
  (void)app;
  Callback *cb = user_data;
  napi_env env = cb->host->env;
  napi_handle_scope scope = NULL;
  if (napi_open_handle_scope(env, &scope) != napi_ok) {
    return;
  }
  napi_value argv[3] = {u64_value(env, request), number(env, kind), lent(env, url)};
  if (argv[0] && argv[1] && argv[2]) {
    call_js(cb->host, cb->fn, 3, argv);
  } else {
    lost(cb->host);
  }
  napi_close_handle_scope(env, scope);
}

static void on_log(void *user_data, uint32_t level, ErkStr message) {
  Callback *cb = user_data;
  napi_env env = cb->host->env;
  napi_handle_scope scope = NULL;
  if (napi_open_handle_scope(env, &scope) != napi_ok) {
    return;
  }
  napi_value argv[2] = {number(env, level), lent(env, message)};
  if (argv[0] && argv[1]) {
    call_js(cb->host, cb->fn, 2, argv);
  } else {
    lost(cb->host);
  }
  napi_close_handle_scope(env, scope);
}

/* read(): a string, or null/undefined when the clipboard holds no text. */
static ErkStatus on_clipboard_read(void *user_data, ErkStr *text) {
  Callback *cb = user_data;
  napi_env env = cb->host->env;
  napi_handle_scope scope = NULL;
  ErkStatus status = ERK_ERR_NOT_FOUND;
  if (napi_open_handle_scope(env, &scope) != napi_ok) {
    return status;
  }
  napi_value result = call_js(cb->host, cb->fn, 0, NULL);
  if (result && given(env, result)) {
    Text read;
    if (text_of(env, result, &read)) {
      char *copy = malloc(read.len + 1);
      if (copy) {
        memcpy(copy, read.data, read.len);
        copy[read.len] = '\0';
        free(cb->keep);
        cb->keep = copy;
        text->ptr = copy;
        text->len = read.len;
        status = ERK_OK;
      }
      text_free(&read);
    } else {
      lost(cb->host);
    }
  }
  napi_close_handle_scope(env, scope);
  return status;
}

static void on_clipboard_write(void *user_data, ErkStr text) {
  Callback *cb = user_data;
  napi_env env = cb->host->env;
  napi_handle_scope scope = NULL;
  if (napi_open_handle_scope(env, &scope) != napi_ok) {
    return;
  }
  napi_value argv[1] = {lent(env, text)};
  if (argv[0]) {
    call_js(cb->host, cb->fn2, 1, argv);
  } else {
    lost(cb->host);
  }
  napi_close_handle_scope(env, scope);
}

/* The app. */

/* Freed with its external once the app is destroyed. An app the program
 * dropped without destroy stays, with the functions it holds: its
 * callbacks still point here, and Erk is not called from a finalizer. */
static void host_finalize(napi_env env, void *data, void *hint) {
  (void)env;
  (void)hint;
  Host *host = data;
  if (!host->app) {
    free(host);
  }
}

/* appCreate({width, height, scale, title, flags, resource, log, logLevel}) */
static napi_value app_create(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS], options;
  if (!get_args(env, info, 1, argv, NULL)) {
    return NULL;
  }
  options = argv[0];
  ErkConfig config;
  memset(&config, 0, sizeof config);
  config.struct_size = sizeof config;
  napi_value width = get(env, options, "width"), height = get(env, options, "height"),
             scale = get(env, options, "scale"), title = get(env, options, "title"),
             flags = get(env, options, "flags"), resource = get(env, options, "resource"),
             log = get(env, options, "log"), level = get(env, options, "logLevel");
  if (!width || !height || !scale || !title || !flags || !resource || !log || !level) {
    return NULL;
  }
  if ((given(env, width) && !u32_of(env, width, &config.width)) ||
      (given(env, height) && !u32_of(env, height, &config.height)) ||
      (given(env, scale) && !f32_of(env, scale, &config.scale)) ||
      (given(env, flags) && !u32_of(env, flags, &config.flags)) ||
      (given(env, level) && !u32_of(env, level, &config.log_level)) ||
      (given(env, resource) && !is_function(env, resource)) ||
      (given(env, log) && !is_function(env, log))) {
    return NULL;
  }
  Text title_text;
  title_text.data = title_text.small;
  if (given(env, title)) {
    if (!text_of(env, title, &title_text)) {
      return NULL;
    }
    config.title = str_of(&title_text);
  }

  Host *host = calloc(1, sizeof *host);
  if (!host) {
    text_free(&title_text);
    napi_throw_error(env, NULL, "out of memory");
    return NULL;
  }
  host->env = env;
  host->module = module_of(env);
  if (given(env, resource)) {
    host->resource = callback_new(env, host, resource, NULL);
    config.resource = on_resource;
    config.resource_user_data = host->resource;
  }
  if (given(env, log)) {
    host->log = callback_new(env, host, log, NULL);
    config.log = on_log;
    config.log_user_data = host->log;
  }
  ErkApp *app = NULL;
  ErkStatus status = ERK_ERR_INVALID_ARGUMENT;
  if ((!given(env, resource) || host->resource) && (!given(env, log) || host->log)) {
    status = erk_app_create(&config, &app);
  }
  text_free(&title_text);
  host->app = app;
  napi_value external = NULL;
  if (status == ERK_OK && !host->pending &&
      napi_create_external(env, host, host_finalize, NULL, &external) == napi_ok &&
      napi_type_tag_object(env, external, &app_tag) == napi_ok) {
    return external;
  }
  /* Nothing to give back: undo it all, then say why. */
  if (app) {
    erk_app_destroy(app);
    host->app = NULL;
  }
  callback_free(host->resource);
  callback_free(host->log);
  bool pending = false;
  napi_is_exception_pending(env, &pending);
  if (!pending) {
    done(env, host, status == ERK_OK ? ERK_ERR_INVALID_ARGUMENT : status, "erk_app_create");
  } else if (host->pending) {
    napi_delete_reference(env, host->pending);
  }
  if (!external) {
    free(host);
  }
  return NULL;
}

static napi_value app_destroy(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  Host *host = NULL;
  if (!get_args(env, info, 1, argv, NULL) || !host_of(env, argv[0], &host)) {
    return NULL;
  }
  ErkStatus status = erk_app_destroy(host->app);
  if (status == ERK_OK) {
    host->app = NULL;
    callback_free(host->resource);
    callback_free(host->log);
    host->resource = host->log = NULL;
  }
  if (!done(env, host, status, "erk_app_destroy")) {
    return NULL;
  }
  return undefined(env);
}

/* Calls that take only the app. */
typedef ErkStatus (*AppFn)(ErkApp *);
typedef struct {
  AppFn fn;
  const char *name;
  int runs; /* Runs the window: a throwing callback closes it. */
} AppSpec;

static napi_value call_app(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  void *data = NULL;
  Host *host = NULL;
  if (!get_args(env, info, 1, argv, &data) || !host_of(env, argv[0], &host)) {
    return NULL;
  }
  const AppSpec *spec = data;
  int was = host->running;
  host->running = was || spec->runs;
  ErkStatus status = spec->fn(host->app);
  host->running = was;
  if (!done(env, host, status, spec->name)) {
    return NULL;
  }
  return undefined(env);
}

static napi_value app_pump(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  Host *host = NULL;
  uint64_t timeout = 0;
  if (!get_args(env, info, 2, argv, NULL) || !host_of(env, argv[0], &host) ||
      !u64_of(env, argv[1], &timeout)) {
    return NULL;
  }
  uint32_t running = 0;
  int was = host->running;
  host->running = 1;
  ErkStatus status = erk_app_pump(host->app, timeout, &running);
  host->running = was;
  if (!done(env, host, status, "erk_app_pump")) {
    return NULL;
  }
  return boolean(env, running);
}

static napi_value app_post(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  Host *host = NULL;
  if (!get_args(env, info, 2, argv, NULL) || !host_of(env, argv[0], &host) ||
      !is_function(env, argv[1])) {
    return NULL;
  }
  Callback *cb = callback_new(env, host, argv[1], NULL);
  if (!cb) {
    return NULL;
  }
  ErkStatus status = erk_app_post(host->app, on_post, cb, callback_free);
  if (status != ERK_OK) {
    callback_free(cb); /* A failed call takes nothing. */
  }
  if (!done(env, host, status, "erk_app_post")) {
    return NULL;
  }
  return undefined(env);
}

/* resourceComplete(app, request, result, mime, data) */
static napi_value resource_complete(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  Host *host = NULL;
  uint64_t request = 0;
  double result = 0;
  if (!get_args(env, info, 3, argv, NULL) || !host_of(env, argv[0], &host) ||
      !u64_of(env, argv[1], &request) || !f64_of(env, argv[2], &result)) {
    return NULL;
  }
  Text mime;
  mime.data = mime.small;
  mime.len = 0;
  if (given(env, argv[3]) && !text_of(env, argv[3], &mime)) {
    return NULL;
  }
  void *bytes = NULL;
  size_t len = 0;
  if (given(env, argv[4])) {
    bool typed = false, buffer = false;
    napi_is_typedarray(env, argv[4], &typed);
    napi_is_arraybuffer(env, argv[4], &buffer);
    if (typed) {
      napi_typedarray_type type;
      size_t count = 0, offset = 0;
      napi_value backing = NULL;
      if (napi_get_typedarray_info(env, argv[4], &type, &count, &bytes, &backing, &offset) !=
              napi_ok ||
          type != napi_uint8_array) {
        text_free(&mime);
        napi_throw_type_error(env, NULL, "expected the bytes as a Uint8Array");
        return NULL;
      }
      len = count;
    } else if (buffer) {
      if (napi_get_arraybuffer_info(env, argv[4], &bytes, &len) != napi_ok) {
        text_free(&mime);
        napi_failed(env);
        return NULL;
      }
    } else {
      text_free(&mime);
      napi_throw_type_error(env, NULL, "expected the bytes as a Uint8Array");
      return NULL;
    }
  }
  ErkStatus status = erk_resource_complete(host->app, request, (ErkStatus)result, str_of(&mime),
                                           bytes, len);
  text_free(&mime);
  if (!done(env, host, status, "erk_resource_complete")) {
    return NULL;
  }
  return undefined(env);
}

static napi_value app_tick(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  Host *host = NULL;
  uint64_t now = 0;
  if (!get_args(env, info, 2, argv, NULL) || !host_of(env, argv[0], &host) ||
      !u64_of(env, argv[1], &now)) {
    return NULL;
  }
  if (!done(env, host, erk_app_tick(host->app, now), "erk_app_tick")) {
    return NULL;
  }
  return undefined(env);
}

static napi_value app_next_tick(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  Host *host = NULL;
  uint64_t at = 0;
  if (!get_args(env, info, 1, argv, NULL) || !host_of(env, argv[0], &host) ||
      !done(env, host, erk_app_next_tick(host->app, &at), "erk_app_next_tick")) {
    return NULL;
  }
  return number(env, (double)at);
}

static napi_value rect_value(napi_env env, float x, float y, float width, float height) {
  napi_value out = NULL;
  TRY(napi_create_object(env, &out));
  if (!set(env, out, "x", number(env, x)) || !set(env, out, "y", number(env, y)) ||
      !set(env, out, "width", number(env, width)) ||
      !set(env, out, "height", number(env, height))) {
    return NULL;
  }
  return out;
}

static napi_value app_caret_rect(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  Host *host = NULL;
  ErkRect rect;
  memset(&rect, 0, sizeof rect);
  rect.struct_size = sizeof rect;
  if (!get_args(env, info, 1, argv, NULL) || !host_of(env, argv[0], &host) ||
      !done(env, host, erk_app_caret_rect(host->app, &rect), "erk_app_caret_rect")) {
    return NULL;
  }
  return rect_value(env, rect.x, rect.y, rect.width, rect.height);
}

/* appSetClipboard(app, read, write) */
static napi_value app_set_clipboard(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  Host *host = NULL;
  if (!get_args(env, info, 3, argv, NULL) || !host_of(env, argv[0], &host) ||
      !is_function(env, argv[1]) || !is_function(env, argv[2])) {
    return NULL;
  }
  Callback *cb = callback_new(env, host, argv[1], argv[2]);
  if (!cb) {
    return NULL;
  }
  ErkStatus status = erk_app_set_clipboard(host->app, on_clipboard_read, on_clipboard_write, cb,
                                           callback_free);
  if (status != ERK_OK) {
    callback_free(cb);
  }
  if (!done(env, host, status, "erk_app_set_clipboard")) {
    return NULL;
  }
  return undefined(env);
}

/* appInput(app, {kind, x, y, dx, dy, button, key, text, modifiers, caret}) */
static napi_value app_input(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  Host *host = NULL;
  if (!get_args(env, info, 2, argv, NULL) || !host_of(env, argv[0], &host)) {
    return NULL;
  }
  ErkInput input;
  memset(&input, 0, sizeof input);
  input.struct_size = sizeof input;
  static const char *const u32_names[] = {"kind", "button", "key", "modifiers", "caret"};
  uint32_t *u32_fields[] = {&input.kind, &input.button, &input.key, &input.modifiers,
                            &input.caret};
  for (size_t i = 0; i < 5; i++) {
    napi_value v = get(env, argv[1], u32_names[i]);
    if (!v || (given(env, v) && !u32_of(env, v, u32_fields[i]))) {
      return NULL;
    }
  }
  static const char *const f32_names[] = {"x", "y", "dx", "dy"};
  float *f32_fields[] = {&input.x, &input.y, &input.dx, &input.dy};
  for (size_t i = 0; i < 4; i++) {
    napi_value v = get(env, argv[1], f32_names[i]);
    if (!v || (given(env, v) && !f32_of(env, v, f32_fields[i]))) {
      return NULL;
    }
  }
  Text text;
  text.data = text.small;
  text.len = 0;
  napi_value t = get(env, argv[1], "text");
  if (!t || (given(env, t) && !text_of(env, t, &text))) {
    return NULL;
  }
  input.text = str_of(&text);
  ErkStatus status = erk_app_input(host->app, &input);
  text_free(&text);
  if (!done(env, host, status, "erk_app_input")) {
    return NULL;
  }
  return undefined(env);
}

/* appFrame(app): {width, height, rgba}, the pixels copied. */
static napi_value app_frame(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  Host *host = NULL;
  ErkFrame frame;
  memset(&frame, 0, sizeof frame);
  frame.struct_size = sizeof frame;
  if (!get_args(env, info, 1, argv, NULL) || !host_of(env, argv[0], &host) ||
      !done(env, host, erk_app_frame(host->app, &frame), "erk_app_frame")) {
    return NULL;
  }
  void *data = NULL;
  napi_value buffer = NULL, rgba = NULL, out = NULL;
  TRY(napi_create_arraybuffer(env, frame.len, &data, &buffer));
  if (frame.len) {
    memcpy(data, frame.rgba, frame.len);
  }
  TRY(napi_create_typedarray(env, napi_uint8_array, frame.len, buffer, 0, &rgba));
  TRY(napi_create_object(env, &out));
  if (!set(env, out, "width", number(env, frame.width)) ||
      !set(env, out, "height", number(env, frame.height)) || !set(env, out, "rgba", rgba)) {
    return NULL;
  }
  return out;
}

/* Calls on a node. */

typedef ErkStatus (*NodeFn)(ErkApp *, ErkNodeId);
typedef ErkStatus (*NodeStrFn)(ErkApp *, ErkNodeId, ErkStr);
typedef ErkStatus (*NodeStr2Fn)(ErkApp *, ErkNodeId, ErkStr, ErkStr);
typedef ErkStatus (*ReadFn)(ErkApp *, ErkNodeId, ErkStr, char *, size_t, size_t *);
typedef ErkStatus (*NodeOutFn)(ErkApp *, ErkNodeId, ErkNodeId *);
typedef ErkStatus (*NodeSizeFn)(ErkApp *, ErkNodeId, size_t *);
typedef ErkStatus (*NodeU32Fn)(ErkApp *, ErkNodeId, uint32_t *);
typedef ErkStatus (*StrOutFn)(ErkApp *, ErkStr, ErkNodeId *);

typedef struct {
  const void *fn;
  const char *name;
  int texts; /* How many string arguments follow the node. */
  int read;  /* Reads a string into a buffer. */
} NodeSpec;

/* Adapters: the reads without a name, to one signature. */
static ErkStatus read_text(ErkApp *app, ErkNodeId node, ErkStr unused, char *buf, size_t cap,
                           size_t *len) {
  (void)unused;
  return erk_node_text(app, node, buf, cap, len);
}
static ErkStatus read_value(ErkApp *app, ErkNodeId node, ErkStr unused, char *buf, size_t cap,
                            size_t *len) {
  (void)unused;
  return erk_node_value(app, node, buf, cap, len);
}
static ErkStatus read_tag(ErkApp *app, ErkNodeId node, ErkStr unused, char *buf, size_t cap,
                          size_t *len) {
  (void)unused;
  return erk_node_tag(app, node, buf, cap, len);
}
static ErkStatus read_return_value(ErkApp *app, ErkNodeId node, ErkStr unused, char *buf,
                                   size_t cap, size_t *len) {
  (void)unused;
  return erk_dialog_return_value(app, node, buf, cap, len);
}

/* A string Erk writes into the caller's buffer: on the stack, else as
 * long as Erk says it needs. */
static napi_value read_string(napi_env env, Host *host, ReadFn fn, ErkNodeId node, ErkStr name,
                              const char *function) {
  char small[256];
  char *data = small;
  size_t len = 0;
  ErkStatus status = fn(host->app, node, name, small, sizeof small, &len);
  if (status == ERK_ERR_BUFFER_TOO_SMALL) {
    data = malloc(len ? len : 1);
    if (!data) {
      napi_throw_error(env, NULL, "out of memory");
      return NULL;
    }
    size_t cap = len;
    status = fn(host->app, node, name, data, cap, &len);
  }
  napi_value out = NULL;
  if (done(env, host, status, function) &&
      napi_create_string_utf8(env, data, len, &out) != napi_ok) {
    napi_failed(env);
    out = NULL;
  }
  if (data != small) {
    free(data);
  }
  return out;
}

/* (app, node, ...texts): void, or the string read. */
static napi_value call_node(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  void *data = NULL;
  Host *host = NULL;
  uint64_t node = 0;
  if (!get_args(env, info, 2, argv, &data) || !host_of(env, argv[0], &host) ||
      !u64_of(env, argv[1], &node)) {
    return NULL;
  }
  const NodeSpec *spec = data;
  Text texts[2];
  texts[0].data = texts[0].small;
  texts[1].data = texts[1].small;
  for (int i = 0; i < spec->texts; i++) {
    if (!text_of(env, argv[2 + i], &texts[i])) {
      text_free(&texts[0]);
      return NULL;
    }
  }
  napi_value out = NULL;
  if (spec->read) {
    ErkStr name = {NULL, 0};
    if (spec->texts) {
      name = str_of(&texts[0]);
    }
    out = read_string(env, host, (ReadFn)spec->fn, node, name, spec->name);
  } else {
    ErkStatus status;
    if (spec->texts == 0) {
      status = ((NodeFn)spec->fn)(host->app, node);
    } else if (spec->texts == 1) {
      status = ((NodeStrFn)spec->fn)(host->app, node, str_of(&texts[0]));
    } else {
      status = ((NodeStr2Fn)spec->fn)(host->app, node, str_of(&texts[0]), str_of(&texts[1]));
    }
    if (done(env, host, status, spec->name)) {
      out = undefined(env);
    }
  }
  text_free(&texts[0]);
  text_free(&texts[1]);
  return out;
}

/* (app, node): a node, a count or a kind. */
typedef struct {
  const void *fn;
  const char *name;
  char out; /* 'n' node, 's' size, 'u' u32, 'b' bool */
} OutSpec;

static napi_value call_node_out(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  void *data = NULL;
  Host *host = NULL;
  uint64_t node = 0;
  if (!get_args(env, info, 2, argv, &data) || !host_of(env, argv[0], &host) ||
      !u64_of(env, argv[1], &node)) {
    return NULL;
  }
  const OutSpec *spec = data;
  ErkStatus status;
  ErkNodeId id = ERK_NODE_NONE;
  size_t size = 0;
  uint32_t u32 = 0;
  switch (spec->out) {
  case 'n':
    status = ((NodeOutFn)spec->fn)(host->app, node, &id);
    break;
  case 's':
    status = ((NodeSizeFn)spec->fn)(host->app, node, &size);
    break;
  default:
    status = ((NodeU32Fn)spec->fn)(host->app, node, &u32);
    break;
  }
  if (!done(env, host, status, spec->name)) {
    return NULL;
  }
  switch (spec->out) {
  case 'n':
    return u64_value(env, id);
  case 's':
    return number(env, (double)size);
  case 'b':
    return boolean(env, u32);
  default:
    return number(env, u32);
  }
}

/* (app, text): a new node. */
static napi_value call_str_out(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  void *data = NULL;
  Host *host = NULL;
  Text text;
  if (!get_args(env, info, 2, argv, &data) || !host_of(env, argv[0], &host) ||
      !text_of(env, argv[1], &text)) {
    return NULL;
  }
  const OutSpec *spec = data;
  ErkNodeId id = ERK_NODE_NONE;
  ErkStatus status = ((StrOutFn)spec->fn)(host->app, str_of(&text), &id);
  text_free(&text);
  if (!done(env, host, status, spec->name)) {
    return NULL;
  }
  return u64_value(env, id);
}

static napi_value load_html(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  Host *host = NULL;
  Text html;
  if (!get_args(env, info, 2, argv, NULL) || !host_of(env, argv[0], &host) ||
      !text_of(env, argv[1], &html)) {
    return NULL;
  }
  ErkStatus status = erk_load_html(host->app, str_of(&html));
  text_free(&html);
  if (!done(env, host, status, "erk_load_html")) {
    return NULL;
  }
  return undefined(env);
}

/* resourceChanged(app, url): whether the document had asked for it. */
static napi_value resource_changed(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  Host *host = NULL;
  Text url;
  if (!get_args(env, info, 2, argv, NULL) || !host_of(env, argv[0], &host) ||
      !text_of(env, argv[1], &url)) {
    return NULL;
  }
  uint32_t asked = 0;
  ErkStatus status = erk_resource_changed(host->app, str_of(&url), &asked);
  text_free(&url);
  if (!done(env, host, status, "erk_resource_changed")) {
    return NULL;
  }
  return boolean(env, asked);
}

/* devtoolsEnable(app, key). */
static napi_value devtools_enable(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  Host *host = NULL;
  uint32_t key = 0;
  if (!get_args(env, info, 2, argv, NULL) || !host_of(env, argv[0], &host) ||
      !u32_of(env, argv[1], &key)) {
    return NULL;
  }
  if (!done(env, host, erk_devtools_enable(host->app, key), "erk_devtools_enable")) {
    return NULL;
  }
  return undefined(env);
}

static napi_value document_root(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  Host *host = NULL;
  ErkNodeId root = ERK_NODE_NONE;
  if (!get_args(env, info, 1, argv, NULL) || !host_of(env, argv[0], &host) ||
      !done(env, host, erk_document_root(host->app, &root), "erk_document_root")) {
    return NULL;
  }
  return u64_value(env, root);
}

/* query(app, scope, selector): the first match, or 0n. */
static napi_value query(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  Host *host = NULL;
  uint64_t scope = 0;
  Text selector;
  if (!get_args(env, info, 3, argv, NULL) || !host_of(env, argv[0], &host) ||
      !u64_of(env, argv[1], &scope) || !text_of(env, argv[2], &selector)) {
    return NULL;
  }
  ErkNodeId out = ERK_NODE_NONE;
  ErkStatus status = erk_query(host->app, scope, str_of(&selector), &out);
  text_free(&selector);
  if (!done(env, host, status, "erk_query")) {
    return NULL;
  }
  return u64_value(env, out);
}

/* queryAll(app, scope, selector): every match, an array of BigInts. */
static napi_value query_all(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  Host *host = NULL;
  uint64_t scope = 0;
  Text selector;
  if (!get_args(env, info, 3, argv, NULL) || !host_of(env, argv[0], &host) ||
      !u64_of(env, argv[1], &scope) || !text_of(env, argv[2], &selector)) {
    return NULL;
  }
  ErkNodeId small[64];
  ErkNodeId *ids = small;
  size_t len = 0;
  ErkStatus status = erk_query_all(host->app, scope, str_of(&selector), small, 64, &len);
  if (status == ERK_ERR_BUFFER_TOO_SMALL) {
    ids = malloc(len * sizeof *ids);
    if (!ids) {
      text_free(&selector);
      napi_throw_error(env, NULL, "out of memory");
      return NULL;
    }
    size_t cap = len;
    status = erk_query_all(host->app, scope, str_of(&selector), ids, cap, &len);
  }
  text_free(&selector);
  napi_value out = NULL;
  if (done(env, host, status, "erk_query_all") &&
      napi_create_array_with_length(env, len, &out) == napi_ok) {
    for (size_t i = 0; i < len; i++) {
      napi_value id = u64_value(env, ids[i]);
      if (!id || napi_set_element(env, out, (uint32_t)i, id) != napi_ok) {
        napi_failed(env);
        out = NULL;
        break;
      }
    }
  }
  if (ids != small) {
    free(ids);
  }
  return out;
}

/* nodeAppend(app, parent, child), nodeInsertBefore(app, parent, child, before) */
static napi_value node_append(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  Host *host = NULL;
  uint64_t parent = 0, child = 0;
  if (!get_args(env, info, 3, argv, NULL) || !host_of(env, argv[0], &host) ||
      !u64_of(env, argv[1], &parent) || !u64_of(env, argv[2], &child) ||
      !done(env, host, erk_node_append(host->app, parent, child), "erk_node_append")) {
    return NULL;
  }
  return undefined(env);
}

static napi_value node_insert_before(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  Host *host = NULL;
  uint64_t parent = 0, child = 0, before = 0;
  if (!get_args(env, info, 4, argv, NULL) || !host_of(env, argv[0], &host) ||
      !u64_of(env, argv[1], &parent) || !u64_of(env, argv[2], &child) ||
      !u64_of(env, argv[3], &before) ||
      !done(env, host, erk_node_insert_before(host->app, parent, child, before),
            "erk_node_insert_before")) {
    return NULL;
  }
  return undefined(env);
}

/* dialogClose(app, node, returnValue?): undefined keeps the old value. */
static napi_value dialog_close(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  Host *host = NULL;
  uint64_t node = 0;
  if (!get_args(env, info, 2, argv, NULL) || !host_of(env, argv[0], &host) ||
      !u64_of(env, argv[1], &node)) {
    return NULL;
  }
  Text value;
  value.data = value.small;
  ErkStr returned = {NULL, 0};
  if (given(env, argv[2])) {
    if (!text_of(env, argv[2], &value)) {
      return NULL;
    }
    returned = str_of(&value);
  }
  ErkStatus status = erk_dialog_close(host->app, node, returned);
  text_free(&value);
  if (!done(env, host, status, "erk_dialog_close")) {
    return NULL;
  }
  return undefined(env);
}

static napi_value node_set_checked(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  Host *host = NULL;
  uint64_t node = 0;
  bool checked = false;
  if (!get_args(env, info, 3, argv, NULL) || !host_of(env, argv[0], &host) ||
      !u64_of(env, argv[1], &node)) {
    return NULL;
  }
  if (napi_get_value_bool(env, argv[2], &checked) != napi_ok) {
    napi_throw_type_error(env, NULL, "expected a boolean");
    return NULL;
  }
  if (!done(env, host, erk_node_set_checked(host->app, node, checked ? 1 : 0),
            "erk_node_set_checked")) {
    return NULL;
  }
  return undefined(env);
}

static napi_value node_has_class(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  Host *host = NULL;
  uint64_t node = 0;
  Text name;
  if (!get_args(env, info, 3, argv, NULL) || !host_of(env, argv[0], &host) ||
      !u64_of(env, argv[1], &node) || !text_of(env, argv[2], &name)) {
    return NULL;
  }
  uint32_t has = 0;
  ErkStatus status = erk_node_has_class(host->app, node, str_of(&name), &has);
  text_free(&name);
  if (!done(env, host, status, "erk_node_has_class")) {
    return NULL;
  }
  return boolean(env, has);
}

static napi_value node_child_at(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  Host *host = NULL;
  uint64_t node = 0;
  size_t index = 0;
  ErkNodeId child = ERK_NODE_NONE;
  if (!get_args(env, info, 3, argv, NULL) || !host_of(env, argv[0], &host) ||
      !u64_of(env, argv[1], &node) || !size_of(env, argv[2], &index) ||
      !done(env, host, erk_node_child_at(host->app, node, index, &child), "erk_node_child_at")) {
    return NULL;
  }
  return u64_value(env, child);
}

/* nodeAttributeAt(app, node, index): [name, value]. */
static napi_value node_attribute_at(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  Host *host = NULL;
  uint64_t node = 0;
  size_t index = 0;
  if (!get_args(env, info, 3, argv, NULL) || !host_of(env, argv[0], &host) ||
      !u64_of(env, argv[1], &node) || !size_of(env, argv[2], &index)) {
    return NULL;
  }
  ErkString name = {NULL, 0}, value = {NULL, 0};
  ErkStatus status = erk_node_attribute_at(host->app, node, index, &name, &value);
  napi_value out = NULL;
  if (done(env, host, status, "erk_node_attribute_at")) {
    ErkStr n = {name.ptr, name.len}, v = {value.ptr, value.len};
    napi_value pair[2] = {lent(env, n), lent(env, v)};
    if (pair[0] && pair[1] && napi_create_array_with_length(env, 2, &out) == napi_ok &&
        napi_set_element(env, out, 0, pair[0]) == napi_ok &&
        napi_set_element(env, out, 1, pair[1]) == napi_ok) {
      /* out is the pair */
    } else {
      napi_failed(env);
      out = NULL;
    }
  }
  erk_string_free(name);
  erk_string_free(value);
  return out;
}

static napi_value node_box(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  Host *host = NULL;
  uint64_t node = 0;
  ErkBox box;
  memset(&box, 0, sizeof box);
  box.struct_size = sizeof box;
  if (!get_args(env, info, 2, argv, NULL) || !host_of(env, argv[0], &host) ||
      !u64_of(env, argv[1], &node) ||
      !done(env, host, erk_node_box(host->app, node, &box), "erk_node_box")) {
    return NULL;
  }
  napi_value out = rect_value(env, box.x, box.y, box.width, box.height);
  if (!out || !set(env, out, "margin", float_array(env, box.margin, 4)) ||
      !set(env, out, "border", float_array(env, box.border, 4)) ||
      !set(env, out, "padding", float_array(env, box.padding, 4))) {
    return NULL;
  }
  return out;
}

static napi_value node_computed_style(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  Host *host = NULL;
  uint64_t node = 0;
  if (!get_args(env, info, 2, argv, NULL) || !host_of(env, argv[0], &host) ||
      !u64_of(env, argv[1], &node)) {
    return NULL;
  }
  ErkString style = {NULL, 0};
  ErkStatus status = erk_node_computed_style(host->app, node, &style);
  napi_value out = NULL;
  if (done(env, host, status, "erk_node_computed_style")) {
    ErkStr s = {style.ptr, style.len};
    out = lent(env, s);
  }
  erk_string_free(style);
  return out;
}

static napi_value inspect_at(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  Host *host = NULL;
  float x = 0, y = 0;
  ErkNodeId out = ERK_NODE_NONE;
  if (!get_args(env, info, 3, argv, NULL) || !host_of(env, argv[0], &host) ||
      !f32_of(env, argv[1], &x) || !f32_of(env, argv[2], &y) ||
      !done(env, host, erk_inspect_at(host->app, x, y, &out), "erk_inspect_at")) {
    return NULL;
  }
  return u64_value(env, out);
}

static napi_value last_frame_timings(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  Host *host = NULL;
  ErkFrameTimings t;
  memset(&t, 0, sizeof t);
  t.struct_size = sizeof t;
  if (!get_args(env, info, 1, argv, NULL) || !host_of(env, argv[0], &host) ||
      !done(env, host, erk_last_frame_timings(host->app, &t), "erk_last_frame_timings")) {
    return NULL;
  }
  napi_value out = NULL;
  TRY(napi_create_object(env, &out));
  if (!set(env, out, "frame", number(env, (double)t.frame)) ||
      !set(env, out, "styleNs", number(env, (double)t.style_ns)) ||
      !set(env, out, "layoutNs", number(env, (double)t.layout_ns)) ||
      !set(env, out, "displayListNs", number(env, (double)t.display_list_ns)) ||
      !set(env, out, "rasterNs", number(env, (double)t.raster_ns))) {
    return NULL;
  }
  return out;
}

static napi_value access_tree(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  Host *host = NULL;
  size_t count = 0;
  if (!get_args(env, info, 1, argv, NULL) || !host_of(env, argv[0], &host) ||
      !done(env, host, erk_access_tree(host->app, &count), "erk_access_tree")) {
    return NULL;
  }
  return number(env, (double)count);
}

static napi_value access_node(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  Host *host = NULL;
  size_t index = 0;
  ErkAccessNode n;
  memset(&n, 0, sizeof n);
  n.struct_size = sizeof n;
  if (!get_args(env, info, 2, argv, NULL) || !host_of(env, argv[0], &host) ||
      !size_of(env, argv[1], &index) ||
      !done(env, host, erk_access_node(host->app, index, &n), "erk_access_node")) {
    return NULL;
  }
  napi_value out = rect_value(env, n.x, n.y, n.width, n.height);
  if (!out || !set(env, out, "role", number(env, n.role)) ||
      !set(env, out, "node", u64_value(env, n.node)) ||
      !set(env, out, "flags", number(env, n.flags)) ||
      !set(env, out, "level", number(env, n.level)) || !set(env, out, "name", lent(env, n.name)) ||
      !set(env, out, "value", lent(env, n.value)) ||
      !set(env, out, "childCount", number(env, (double)n.child_count))) {
    return NULL;
  }
  return out;
}

static napi_value access_child(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  Host *host = NULL;
  size_t index = 0, at = 0, out = 0;
  if (!get_args(env, info, 3, argv, NULL) || !host_of(env, argv[0], &host) ||
      !size_of(env, argv[1], &index) || !size_of(env, argv[2], &at) ||
      !done(env, host, erk_access_child(host->app, index, at, &out), "erk_access_child")) {
    return NULL;
  }
  return number(env, (double)out);
}

/* Events. */

/* on(app, node, kind, fn), onCapture(...): the subscription, a BigInt. */
typedef ErkStatus (*OnFn)(ErkApp *, ErkNodeId, uint32_t, ErkEventFn, void *, ErkDestroyFn,
                          ErkSubscription *);
typedef struct {
  OnFn fn;
  const char *name;
} OnSpec;

static napi_value call_on(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  void *data = NULL;
  Host *host = NULL;
  uint64_t node = 0;
  uint32_t kind = 0;
  if (!get_args(env, info, 4, argv, &data) || !host_of(env, argv[0], &host) ||
      !u64_of(env, argv[1], &node) || !u32_of(env, argv[2], &kind) ||
      !is_function(env, argv[3])) {
    return NULL;
  }
  const OnSpec *spec = data;
  Callback *cb = callback_new(env, host, argv[3], NULL);
  if (!cb) {
    return NULL;
  }
  ErkSubscription subscription = 0;
  ErkStatus status = spec->fn(host->app, node, kind, on_event, cb, callback_free, &subscription);
  if (status != ERK_OK) {
    callback_free(cb); /* A call that fails takes nothing. */
  }
  if (!done(env, host, status, spec->name)) {
    return NULL;
  }
  return u64_value(env, subscription);
}

static napi_value off(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  Host *host = NULL;
  uint64_t subscription = 0;
  if (!get_args(env, info, 2, argv, NULL) || !host_of(env, argv[0], &host) ||
      !u64_of(env, argv[1], &subscription) ||
      !done(env, host, erk_off(host->app, subscription), "erk_off")) {
    return NULL;
  }
  return undefined(env);
}

/* The batch.
 *
 * apply(app, kinds, nodes, lengths, text): mutation i is kinds[i] (a
 * Uint32Array), its node, parent and before at nodes[3i..3i+2] (a
 * BigUint64Array), its name and value the next pieces of `text`, one
 * string, as long as lengths[2i] and lengths[2i+1] say (an Int32Array of
 * UTF-16 code units; -1 for none). Returns the created ids, a
 * BigUint64Array. A mutation that fails throws its ErkError with
 * `failedAt`.
 *
 * Typed arrays and one string, read with one call each: B21 measured an
 * array of objects at three times the single calls, and an array of
 * strings, read element by element, at 250 ns a change more than them
 * (M6.4). The UTF-16 is made UTF-8 here, a lone surrogate as U+FFFD, as
 * Node-API makes every other string. */

/* UTF-16 to UTF-8: at most three bytes a code unit. */
static size_t utf8_of(const char16_t *in, size_t units, char *out) {
  size_t n = 0;
  for (size_t i = 0; i < units; i++) {
    uint32_t c = in[i];
    if (c >= 0xD800 && c <= 0xDBFF && i + 1 < units && in[i + 1] >= 0xDC00 &&
        in[i + 1] <= 0xDFFF) {
      c = 0x10000 + ((c - 0xD800) << 10) + (in[i + 1] - 0xDC00);
      i++;
    } else if (c >= 0xD800 && c <= 0xDFFF) {
      c = 0xFFFD;
    }
    if (c < 0x80) {
      out[n++] = (char)c;
    } else if (c < 0x800) {
      out[n++] = (char)(0xC0 | (c >> 6));
      out[n++] = (char)(0x80 | (c & 0x3F));
    } else if (c < 0x10000) {
      out[n++] = (char)(0xE0 | (c >> 12));
      out[n++] = (char)(0x80 | ((c >> 6) & 0x3F));
      out[n++] = (char)(0x80 | (c & 0x3F));
    } else {
      out[n++] = (char)(0xF0 | (c >> 18));
      out[n++] = (char)(0x80 | ((c >> 12) & 0x3F));
      out[n++] = (char)(0x80 | ((c >> 6) & 0x3F));
      out[n++] = (char)(0x80 | (c & 0x3F));
    }
  }
  return n;
}

static bool typed_of(napi_env env, napi_value value, napi_typedarray_type type, size_t *length,
                     void **data) {
  bool typed = false;
  napi_typedarray_type got;
  napi_value backing = NULL;
  size_t offset = 0;
  return napi_is_typedarray(env, value, &typed) == napi_ok && typed &&
         napi_get_typedarray_info(env, value, &got, length, data, &backing, &offset) ==
             napi_ok &&
         got == type;
}

static napi_value apply(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  Host *host = NULL;
  if (!get_args(env, info, 5, argv, NULL) || !host_of(env, argv[0], &host)) {
    return NULL;
  }
  size_t count = 0, node_count = 0, length_count = 0, units = 0;
  void *kinds_data = NULL, *nodes_data = NULL, *lengths_data = NULL;
  napi_valuetype text_type;
  if (!typed_of(env, argv[1], napi_uint32_array, &count, &kinds_data) ||
      !typed_of(env, argv[2], napi_biguint64_array, &node_count, &nodes_data) ||
      !typed_of(env, argv[3], napi_int32_array, &length_count, &lengths_data) ||
      napi_typeof(env, argv[4], &text_type) != napi_ok || text_type != napi_string ||
      napi_get_value_string_utf16(env, argv[4], NULL, 0, &units) != napi_ok) {
    napi_throw_type_error(env, NULL,
                          "expected kinds (Uint32Array), nodes (BigUint64Array), lengths "
                          "(Int32Array), text (string)");
    return NULL;
  }
  if (node_count < 3 * count || length_count < 2 * count) {
    napi_throw_range_error(env, NULL, "nodes needs 3 entries a mutation, lengths 2");
    return NULL;
  }
  const uint32_t *kinds = kinds_data;
  const uint64_t *nodes = nodes_data;
  const int32_t *lengths = lengths_data;
  size_t used = 0;
  for (size_t i = 0; i < 2 * count; i++) {
    if (lengths[i] < -1 || (lengths[i] > 0 && (size_t)lengths[i] > units - used)) {
      napi_throw_range_error(env, NULL, "lengths: -1, or pieces of the text");
      return NULL;
    }
    used += lengths[i] > 0 ? (size_t)lengths[i] : 0;
  }
  if (used != units) {
    napi_throw_range_error(env, NULL, "lengths: the pieces are the whole text");
    return NULL;
  }
  ErkMutation *batch = calloc(count ? count : 1, sizeof *batch);
  char16_t *wide = malloc((units + 1) * sizeof *wide);
  char *arena = malloc(3 * units + 1);
  napi_value created_buffer = NULL, created = NULL;
  void *created_data = NULL;
  napi_value out = NULL;
  if (!batch || !wide || !arena) {
    napi_throw_error(env, NULL, "out of memory");
    goto end;
  }
  if (napi_get_value_string_utf16(env, argv[4], wide, units + 1, &units) != napi_ok) {
    napi_failed(env);
    goto end;
  }
  size_t at = 0, written = 0;
  for (size_t i = 0; i < count; i++) {
    ErkMutation *m = &batch[i];
    m->struct_size = sizeof *m;
    m->kind = kinds[i];
    m->node = nodes[3 * i];
    m->parent = nodes[3 * i + 1];
    m->before = nodes[3 * i + 2];
    ErkStr *field[2] = {&m->name, &m->value};
    for (int f = 0; f < 2; f++) {
      int32_t len = lengths[2 * i + f];
      if (len < 0) {
        continue;
      }
      size_t bytes = utf8_of(wide + at, (size_t)len, arena + written);
      field[f]->ptr = arena + written;
      field[f]->len = bytes;
      at += (size_t)len;
      written += bytes;
    }
  }
  if (napi_create_arraybuffer(env, count * sizeof(uint64_t), &created_data, &created_buffer) !=
          napi_ok ||
      napi_create_typedarray(env, napi_biguint64_array, count, created_buffer, 0, &created) !=
          napi_ok) {
    napi_failed(env);
    goto end;
  }
  size_t failed_at = 0;
  ErkStatus status = erk_apply(host->app, batch, count, created_data, &failed_at);
  if (status != ERK_OK && !host->pending) {
    napi_value error = status_error(env, status, "erk_apply"), where = NULL;
    if (error && napi_create_double(env, (double)failed_at, &where) == napi_ok &&
        napi_set_named_property(env, error, "failedAt", where) == napi_ok) {
      napi_throw(env, error);
    }
    goto end;
  }
  if (done(env, host, status, "erk_apply")) {
    out = created;
  }
end:
  free(batch);
  free(wide);
  free(arena);
  return out;
}

/* The module. */

static napi_value abi_version(napi_env env, napi_callback_info info) {
  (void)info;
  return number(env, erk_abi_version());
}

/* setErrorClass(ErkError): what a failed call throws, made with
 * new ErkError(status, functionName). */
static napi_value set_error_class(napi_env env, napi_callback_info info) {
  napi_value argv[MAX_ARGS];
  if (!get_args(env, info, 1, argv, NULL) || !is_function(env, argv[0])) {
    return NULL;
  }
  Module *module = module_of(env);
  if (module->error_class) {
    napi_delete_reference(env, module->error_class);
    module->error_class = NULL;
  }
  TRY(napi_create_reference(env, argv[0], 1, &module->error_class));
  return undefined(env);
}

/* How many JS functions Erk holds: 0 once every subscription has ended. */
static napi_value callback_count(napi_env env, napi_callback_info info) {
  (void)info;
  return number(env, (double)module_of(env)->live);
}

static void module_finalize(napi_env env, void *data, void *hint) {
  (void)env;
  (void)hint;
  free(data);
}

static const AppSpec app_run_spec = {erk_app_run, "erk_app_run", 1};
static const AppSpec app_close_spec = {erk_app_close, "erk_app_close", 0};
static const AppSpec transaction_begin_spec = {erk_transaction_begin, "erk_transaction_begin", 0};
static const AppSpec transaction_commit_spec = {erk_transaction_commit, "erk_transaction_commit",
                                                0};
static const AppSpec stop_propagation_spec = {erk_event_stop_propagation,
                                              "erk_event_stop_propagation", 0};
static const AppSpec prevent_default_spec = {erk_event_prevent_default,
                                             "erk_event_prevent_default", 0};
static const AppSpec devtools_toggle_spec = {erk_devtools_toggle, "erk_devtools_toggle", 0};

#define NODE(fn, texts, read) {(const void *)(fn), #fn, texts, read}
static const NodeSpec node_focus_spec = NODE(erk_node_focus, 0, 0);
static const NodeSpec node_remove_spec = NODE(erk_node_remove, 0, 0);
static const NodeSpec dialog_show_spec = NODE(erk_dialog_show, 0, 0);
static const NodeSpec dialog_show_modal_spec = NODE(erk_dialog_show_modal, 0, 0);
static const NodeSpec popover_show_spec = NODE(erk_popover_show, 0, 0);
static const NodeSpec popover_hide_spec = NODE(erk_popover_hide, 0, 0);
static const NodeSpec highlight_spec = NODE(erk_highlight, 0, 0);
static const NodeSpec node_set_text_spec = NODE(erk_node_set_text, 1, 0);
static const NodeSpec node_remove_attr_spec = NODE(erk_node_remove_attr, 1, 0);
static const NodeSpec node_set_value_spec = NODE(erk_node_set_value, 1, 0);
static const NodeSpec node_remove_style_property_spec =
    NODE(erk_node_remove_style_property, 1, 0);
static const NodeSpec node_add_class_spec = NODE(erk_node_add_class, 1, 0);
static const NodeSpec node_remove_class_spec = NODE(erk_node_remove_class, 1, 0);
static const NodeSpec node_set_attr_spec = NODE(erk_node_set_attr, 2, 0);
static const NodeSpec node_set_style_property_spec = NODE(erk_node_set_style_property, 2, 0);
static const NodeSpec node_attr_spec = NODE(erk_node_attr, 1, 1);
static const NodeSpec node_style_property_spec = NODE(erk_node_style_property, 1, 1);
/* The reads without a name go through their adapters; the name is the
 * C function's. */
static const NodeSpec node_text_spec = {(const void *)read_text, "erk_node_text", 0, 1};
static const NodeSpec node_value_spec = {(const void *)read_value, "erk_node_value", 0, 1};
static const NodeSpec node_tag_spec = {(const void *)read_tag, "erk_node_tag", 0, 1};
static const NodeSpec dialog_return_value_spec = {(const void *)read_return_value,
                                                  "erk_dialog_return_value", 0, 1};

#define OUT(fn, out) {(const void *)(fn), #fn, out}
static const OutSpec node_parent_spec = OUT(erk_node_parent, 'n');
static const OutSpec node_child_count_spec = OUT(erk_node_child_count, 's');
static const OutSpec node_attribute_count_spec = OUT(erk_node_attribute_count, 's');
static const OutSpec node_kind_spec = OUT(erk_node_kind, 'u');
static const OutSpec node_checked_spec = OUT(erk_node_checked, 'b');
static const OutSpec node_create_spec = OUT(erk_node_create, 'n');
static const OutSpec text_create_spec = OUT(erk_text_create, 'n');

static const OnSpec on_spec = {erk_on, "erk_on"};
static const OnSpec on_capture_spec = {erk_on_capture, "erk_on_capture"};

typedef struct {
  const char *name;
  napi_callback cb;
  const void *data;
} Export;

static const Export exports_table[] = {
    {"abiVersion", abi_version, NULL},
    {"setErrorClass", set_error_class, NULL},
    {"callbackCount", callback_count, NULL},
    {"appCreate", app_create, NULL},
    {"appDestroy", app_destroy, NULL},
    {"appRun", call_app, &app_run_spec},
    {"appPump", app_pump, NULL},
    {"appClose", call_app, &app_close_spec},
    {"appPost", app_post, NULL},
    {"resourceComplete", resource_complete, NULL},
    {"appTick", app_tick, NULL},
    {"appNextTick", app_next_tick, NULL},
    {"appCaretRect", app_caret_rect, NULL},
    {"appSetClipboard", app_set_clipboard, NULL},
    {"appInput", app_input, NULL},
    {"appFrame", app_frame, NULL},
    {"nodeFocus", call_node, &node_focus_spec},
    {"loadHtml", load_html, NULL},
    {"documentRoot", document_root, NULL},
    {"query", query, NULL},
    {"transactionBegin", call_app, &transaction_begin_spec},
    {"transactionCommit", call_app, &transaction_commit_spec},
    {"nodeSetText", call_node, &node_set_text_spec},
    {"nodeText", call_node, &node_text_spec},
    {"nodeCreate", call_str_out, &node_create_spec},
    {"textCreate", call_str_out, &text_create_spec},
    {"nodeAppend", node_append, NULL},
    {"nodeInsertBefore", node_insert_before, NULL},
    {"nodeRemove", call_node, &node_remove_spec},
    {"nodeSetAttr", call_node, &node_set_attr_spec},
    {"dialogShow", call_node, &dialog_show_spec},
    {"dialogShowModal", call_node, &dialog_show_modal_spec},
    {"dialogClose", dialog_close, NULL},
    {"dialogReturnValue", call_node, &dialog_return_value_spec},
    {"popoverShow", call_node, &popover_show_spec},
    {"popoverHide", call_node, &popover_hide_spec},
    {"nodeRemoveAttr", call_node, &node_remove_attr_spec},
    {"nodeAttr", call_node, &node_attr_spec},
    {"nodeValue", call_node, &node_value_spec},
    {"nodeSetValue", call_node, &node_set_value_spec},
    {"nodeChecked", call_node_out, &node_checked_spec},
    {"nodeSetChecked", node_set_checked, NULL},
    {"nodeSetStyleProperty", call_node, &node_set_style_property_spec},
    {"nodeRemoveStyleProperty", call_node, &node_remove_style_property_spec},
    {"nodeStyleProperty", call_node, &node_style_property_spec},
    {"nodeAddClass", call_node, &node_add_class_spec},
    {"nodeRemoveClass", call_node, &node_remove_class_spec},
    {"nodeHasClass", node_has_class, NULL},
    {"queryAll", query_all, NULL},
    {"apply", apply, NULL},
    {"on", call_on, &on_spec},
    {"onCapture", call_on, &on_capture_spec},
    {"off", off, NULL},
    {"eventStopPropagation", call_app, &stop_propagation_spec},
    {"eventPreventDefault", call_app, &prevent_default_spec},
    {"nodeParent", call_node_out, &node_parent_spec},
    {"nodeChildAt", node_child_at, NULL},
    {"nodeChildCount", call_node_out, &node_child_count_spec},
    {"nodeKind", call_node_out, &node_kind_spec},
    {"nodeTag", call_node, &node_tag_spec},
    {"nodeAttributeCount", call_node_out, &node_attribute_count_spec},
    {"nodeAttributeAt", node_attribute_at, NULL},
    {"nodeBox", node_box, NULL},
    {"nodeComputedStyle", node_computed_style, NULL},
    {"inspectAt", inspect_at, NULL},
    {"highlight", call_node, &highlight_spec},
    {"lastFrameTimings", last_frame_timings, NULL},
    {"accessTree", access_tree, NULL},
    {"accessNode", access_node, NULL},
    {"accessChild", access_child, NULL},
    {"resourceChanged", resource_changed, NULL},
    {"devtoolsEnable", devtools_enable, NULL},
    {"devtoolsToggle", call_app, &devtools_toggle_spec},
};

NAPI_MODULE_INIT() {
  /* Decision 9: the library must be the ABI this addon was built for, or
   * nothing is called. */
  uint32_t abi = erk_abi_version();
  if (abi != ERK_ABI_VERSION) {
    char message[128];
    snprintf(message, sizeof message,
             "erk_ffi has ABI %u, but this addon was built for ABI %u: install matching versions",
             (unsigned)abi, (unsigned)ERK_ABI_VERSION);
    napi_throw_error(env, "ERR_ERK_ABI", message);
    return NULL;
  }
  Module *module = calloc(1, sizeof *module);
  if (!module) {
    napi_throw_error(env, NULL, "out of memory");
    return NULL;
  }
  if (napi_set_instance_data(env, module, module_finalize, NULL) != napi_ok) {
    free(module);
    napi_failed(env);
    return NULL;
  }
  for (size_t i = 0; i < sizeof exports_table / sizeof exports_table[0]; i++) {
    napi_value fn = NULL;
    TRY(napi_create_function(env, exports_table[i].name, NAPI_AUTO_LENGTH, exports_table[i].cb,
                             (void *)exports_table[i].data, &fn));
    TRY(napi_set_named_property(env, exports, exports_table[i].name, fn));
  }
  napi_value built = number(env, ERK_ABI_VERSION);
  if (!built) {
    return NULL;
  }
  TRY(napi_set_named_property(env, exports, "builtAbiVersion", built));
  return exports;
}
