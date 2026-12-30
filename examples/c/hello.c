/* hello.c: Erk from C. A windowless app opens a page, finds its button,
 * subscribes to clicks on it and clicks it; the callback changes the page.
 * CI builds and runs it on every platform, under AddressSanitizer on Linux
 * (p1-contract §11): it also checks that Erk copies the strings it is given,
 * fills buffers whole or not at all, and calls each destroy exactly once.
 * Run as `hello --window` where there is a display (CI: Linux under Xvfb)
 * it also drives a window from its own loop, a turn at a time. It binds
 * DevTools to F12, as a host does (p1-contract §8.1). */

#include <stdio.h>
#include <string.h>

#include "erk.h"

static int failures = 0;

#define CHECK(condition)                                                     \
  do {                                                                       \
    if (!(condition)) {                                                      \
      fprintf(stderr, "%s:%d: %s\n", __FILE__, __LINE__, #condition);       \
      failures++;                                                            \
    }                                                                        \
  } while (0)

static ErkStr str(const char *text) {
  ErkStr s = {text, strlen(text)};
  return s;
}

struct Counter {
  int clicks;
  int destroyed;
  ErkNodeId label;
};

static void on_click(void *user_data, ErkApp *app, const ErkEvent *event) {
  struct Counter *counter = user_data;
  CHECK(event->kind == ERK_EVENT_CLICK);
  counter->clicks++;
  /* Inside a callback the document may change; the loop may not run. */
  CHECK(erk_node_set_text(app, counter->label, str("tıklandı")) == ERK_OK);
  CHECK(erk_app_tick(app, 0) == ERK_ERR_REENTRANT);
}

/* Enter on the focused button would click it: not while this runs. */
static void on_key(void *user_data, ErkApp *app, const ErkEvent *event) {
  (void)user_data;
  CHECK(event->kind == ERK_EVENT_KEY_DOWN);
  CHECK(erk_event_prevent_default(app) == ERK_OK);
}

/* The function keys the page got. */
static void on_function_key(void *user_data, ErkApp *app, const ErkEvent *event) {
  int *keys = user_data;
  (void)app;
  if (event->key >= ERK_KEY_F1 && event->key <= ERK_KEY_F24) {
    (*keys)++;
  }
}

static void on_destroy(void *user_data) {
  struct Counter *counter = user_data;
  counter->destroyed++;
}

/* A window driven from this program's loop (p1-contract §7): the first
 * turn opens it, turns go on until its first frame is painted, and the
 * program closes it. */
static void pumped_window(void) {
  ErkConfig config;
  memset(&config, 0, sizeof config);
  config.struct_size = sizeof config;
  config.width = 200;
  config.height = 100;
  config.title = str("hello.c");
  config.flags = ERK_APP_EMBEDDED_FONTS | ERK_APP_CPU;
  ErkApp *app = NULL;
  CHECK(erk_app_create(&config, &app) == ERK_OK);
  if (app == NULL) {
    return;
  }
  CHECK(erk_load_html(app, str("<p>pencere</p>")) == ERK_OK);

  /* At most 10 ms a turn, 10 s in all. */
  const uint64_t turn = 10000000u;
  uint32_t running = 0;
  int painted = 0;
  ErkFrameTimings timings;
  for (int turns = 0; turns < 1000 && !painted; turns++) {
    CHECK(erk_app_pump(app, turn, &running) == ERK_OK);
    CHECK(running == 1);
    memset(&timings, 0, sizeof timings);
    timings.struct_size = sizeof timings;
    painted = erk_last_frame_timings(app, &timings) == ERK_OK;
  }
  CHECK(painted);

  /* Closed by the program: the window goes at the end of the turn, and
   * every turn after says so without waiting. */
  CHECK(erk_app_close(app) == ERK_OK);
  for (int turns = 0; turns < 1000 && running; turns++) {
    CHECK(erk_app_pump(app, turn, &running) == ERK_OK);
  }
  CHECK(running == 0);
  CHECK(erk_app_pump(app, UINT64_MAX, &running) == ERK_OK);
  CHECK(running == 0);
  /* The process's one event loop was the pump's. */
  CHECK(erk_app_run(app) == ERK_ERR_PLATFORM);
  CHECK(erk_app_destroy(app) == ERK_OK);
}

int main(int argc, char **argv) {
  CHECK(erk_abi_version() == ((0u << 16) | 22u));

  ErkConfig config;
  memset(&config, 0, sizeof config);
  config.struct_size = sizeof config;
  config.width = 320;
  config.height = 200;
  config.flags = ERK_APP_HEADLESS | ERK_APP_EMBEDDED_FONTS;
  ErkApp *app = NULL;
  CHECK(erk_app_create(&config, &app) == ERK_OK);
  if (app == NULL) {
    return 1;
  }

  /* Erk copies the page before the call returns: overwriting it after
   * changes nothing. */
  char page[] = "<body style=\"margin: 0\"><button id=\"b\" style=\"display: block; "
                "width: 100px; height: 40px\">Tıkla</button><p id=\"label\">bekliyor</p>";
  CHECK(erk_load_html(app, str(page)) == ERK_OK);
  memset(page, 'x', sizeof page - 1);
  CHECK(erk_app_tick(app, 1) == ERK_OK);

  ErkNodeId button = ERK_NODE_NONE, label = ERK_NODE_NONE;
  CHECK(erk_query(app, ERK_NODE_NONE, str("#b"), &button) == ERK_OK);
  CHECK(erk_query(app, ERK_NODE_NONE, str("#label"), &label) == ERK_OK);
  CHECK(button != ERK_NODE_NONE && label != ERK_NODE_NONE);

  /* The host builds part of the page: a new paragraph after the label. */
  ErkNodeId body = ERK_NODE_NONE, note = ERK_NODE_NONE, note_text = ERK_NODE_NONE;
  CHECK(erk_query(app, ERK_NODE_NONE, str("body"), &body) == ERK_OK);
  CHECK(erk_node_create(app, str("p"), &note) == ERK_OK);
  CHECK(erk_text_create(app, str("C'den eklendi"), &note_text) == ERK_OK);
  CHECK(erk_node_append(app, note, note_text) == ERK_OK);
  CHECK(erk_node_set_attr(app, note, str("id"), str("note")) == ERK_OK);
  CHECK(erk_node_append(app, body, note) == ERK_OK);
  ErkNodeId found = ERK_NODE_NONE;
  CHECK(erk_query(app, ERK_NODE_NONE, str("body > p#note"), &found) == ERK_OK);
  CHECK(found == note);
  /* Into itself: refused. */
  CHECK(erk_node_append(app, note, note) == ERK_ERR_INVALID_ARGUMENT);
  /* One property of its inline style, as CSSOM sets it. */
  CHECK(erk_node_set_style_property(app, note, str("margin"), str("4px 8px")) == ERK_OK);
  CHECK(erk_node_set_style_property(app, note, str("width"), str("red")) == ERK_ERR_INVALID_ARGUMENT);
  char margin[16];
  size_t margin_len = 0;
  CHECK(erk_node_style_property(app, note, str("margin-left"), margin, sizeof margin, &margin_len) == ERK_OK);
  CHECK(margin_len == 3 && memcmp(margin, "8px", 3) == 0);
  CHECK(erk_node_remove_style_property(app, note, str("margin")) == ERK_OK);
  CHECK(erk_node_style_property(app, note, str("margin-left"), margin, sizeof margin, &margin_len) == ERK_ERR_NOT_FOUND);

  /* What a form control holds: a text field's value, a checkbox checked. */
  ErkNodeId field = ERK_NODE_NONE, checkbox = ERK_NODE_NONE;
  CHECK(erk_node_create(app, str("input"), &field) == ERK_OK);
  CHECK(erk_node_set_attr(app, field, str("value"), str("eski")) == ERK_OK);
  CHECK(erk_node_set_value(app, field, str("yeni değer")) == ERK_OK);
  char value[8];
  size_t value_len = 0;
  memset(value, '#', sizeof value);
  /* "yeni değer" is 11 bytes: too long, and the buffer is left as it was. */
  CHECK(erk_node_value(app, field, value, sizeof value, &value_len) == ERK_ERR_BUFFER_TOO_SMALL);
  CHECK(value_len == 11 && value[0] == '#');
  CHECK(erk_node_set_value(app, field, str("kısa")) == ERK_OK);
  CHECK(erk_node_value(app, field, value, sizeof value, &value_len) == ERK_OK);
  CHECK(value_len == 5 && memcmp(value, "kısa", 5) == 0);
  CHECK(erk_node_create(app, str("input"), &checkbox) == ERK_OK);
  CHECK(erk_node_set_attr(app, checkbox, str("type"), str("checkbox")) == ERK_OK);
  uint32_t checked = 7;
  CHECK(erk_node_checked(app, checkbox, &checked) == ERK_OK && checked == 0);
  CHECK(erk_node_set_checked(app, checkbox, 1) == ERK_OK);
  CHECK(erk_node_checked(app, checkbox, &checked) == ERK_OK && checked == 1);
  CHECK(erk_node_checked(app, field, &checked) == ERK_ERR_NOT_FOUND);
  CHECK(erk_node_remove(app, field) == ERK_OK);
  CHECK(erk_node_remove(app, checkbox) == ERK_OK);

  /* The same in one call: a list of two items, the second naming the
   * first's element by its position in the batch. */
  ErkMutation batch[5];
  memset(batch, 0, sizeof batch);
  for (size_t i = 0; i < 5; i++) {
    batch[i].struct_size = sizeof batch[i];
  }
  batch[0].kind = ERK_MUTATION_CREATE_ELEMENT;
  batch[0].value = str("ul");
  batch[1].kind = ERK_MUTATION_CREATE_ELEMENT;
  batch[1].value = str("li");
  batch[2].kind = ERK_MUTATION_SET_TEXT;
  batch[2].node = ERK_NEW_NODE + 1;
  batch[2].value = str("toplu");
  batch[3].kind = ERK_MUTATION_APPEND;
  batch[3].parent = ERK_NEW_NODE + 0;
  batch[3].node = ERK_NEW_NODE + 1;
  batch[4].kind = ERK_MUTATION_APPEND;
  batch[4].parent = body;
  batch[4].node = ERK_NEW_NODE + 0;
  ErkNodeId created[5];
  size_t failed_at = 0;
  /* In a transaction: no frame shows the list half built. */
  CHECK(erk_transaction_begin(app) == ERK_OK);
  CHECK(erk_apply(app, batch, 5, created, &failed_at) == ERK_OK);
  CHECK(erk_transaction_commit(app) == ERK_OK);
  CHECK(erk_transaction_commit(app) == ERK_ERR_INVALID_ARGUMENT);
  ErkNodeId items[2] = {ERK_NODE_NONE, ERK_NODE_NONE};
  size_t count = 0;
  CHECK(erk_query_all(app, ERK_NODE_NONE, str("ul > li"), items, 2, &count) == ERK_OK);
  CHECK(count == 1 && items[0] == created[1] && created[3] == ERK_NODE_NONE);

  /* A buffer too small is not written; *len says what is needed. */
  char small[4] = {'-', '-', '-', '-'};
  size_t len = 0;
  CHECK(erk_node_text(app, label, small, sizeof small, &len) == ERK_ERR_BUFFER_TOO_SMALL);
  CHECK(len == strlen("bekliyor"));
  CHECK(memcmp(small, "----", 4) == 0);

  struct Counter counter = {0, 0, label};
  ErkSubscription subscription = 0;
  CHECK(erk_on(app, button, ERK_EVENT_CLICK, on_click, &counter, on_destroy, &subscription) ==
        ERK_OK);

  /* Click the middle of the button's box. */
  ErkBox box;
  memset(&box, 0, sizeof box);
  box.struct_size = sizeof box;
  CHECK(erk_node_box(app, button, &box) == ERK_OK);
  ErkInput input;
  memset(&input, 0, sizeof input);
  input.struct_size = sizeof input;
  input.x = box.x + box.width / 2;
  input.y = box.y + box.height / 2;
  input.button = ERK_BUTTON_PRIMARY;
  input.kind = ERK_INPUT_POINTER_DOWN;
  CHECK(erk_app_input(app, &input) == ERK_OK);
  input.kind = ERK_INPUT_POINTER_UP;
  CHECK(erk_app_input(app, &input) == ERK_OK);
  CHECK(counter.clicks == 1);

  /* The press focused the button: Enter clicks it, unless a subscription
   * prevents what the key does by default. */
  CHECK(erk_event_prevent_default(app) == ERK_ERR_INVALID_ARGUMENT);
  ErkSubscription key_subscription = 0;
  CHECK(erk_on(app, button, ERK_EVENT_KEY_DOWN, on_key, NULL, NULL, &key_subscription) == ERK_OK);
  input.kind = ERK_INPUT_KEY_DOWN;
  input.key = ERK_KEY_ENTER;
  CHECK(erk_app_input(app, &input) == ERK_OK);
  CHECK(counter.clicks == 1);
  CHECK(erk_off(app, key_subscription) == ERK_OK);
  CHECK(erk_app_input(app, &input) == ERK_OK);
  CHECK(counter.clicks == 2);

  char text[64];
  CHECK(erk_node_text(app, label, text, sizeof text, &len) == ERK_OK);
  CHECK(len == strlen("tıklandı") && memcmp(text, "tıklandı", len) == 0);
  CHECK(erk_app_tick(app, 2) == ERK_OK);
  ErkFrame frame;
  memset(&frame, 0, sizeof frame);
  frame.struct_size = sizeof frame;
  CHECK(erk_app_frame(app, &frame) == ERK_OK);
  CHECK(frame.width == 320 && frame.height == 200 && frame.len == 320u * 200u * 4u);

  /* What a screen reader is told: the button, named by its text, found
   * by walking the tree from the document down. */
  size_t nodes = 0;
  CHECK(erk_access_tree(app, &nodes) == ERK_OK);
  int reached = 0;
  size_t todo[64];
  size_t pending = 0;
  todo[pending++] = 0;
  while (pending > 0) {
    size_t index = todo[--pending];
    ErkAccessNode node;
    memset(&node, 0, sizeof node);
    node.struct_size = sizeof node;
    CHECK(erk_access_node(app, index, &node) == ERK_OK);
    if (node.node == button) {
      reached++;
      CHECK(node.role == ERK_ROLE_BUTTON && (node.flags & ERK_ACCESS_HAS_NAME));
      CHECK(node.name.len == strlen("Tıkla") && memcmp(node.name.ptr, "Tıkla", node.name.len) == 0);
    }
    for (size_t at = 0; at < node.child_count && pending < 64; at++) {
      CHECK(erk_access_child(app, index, at, &todo[pending++]) == ERK_OK);
    }
  }
  CHECK(reached == 1 && nodes > 1);

  /* DevTools on F12, as in Chrome: the key opens and closes it, and the
   * page never gets it; before that the page does. */
  int function_keys = 0;
  ErkSubscription f_subscription = 0;
  CHECK(erk_on(app, body, ERK_EVENT_KEY_DOWN, on_function_key, &function_keys, NULL, &f_subscription) ==
        ERK_OK);
  input.kind = ERK_INPUT_KEY_DOWN;
  input.key = ERK_KEY_F12;
  CHECK(erk_devtools_toggle(app) == ERK_ERR_NOT_FOUND);
  CHECK(erk_app_input(app, &input) == ERK_OK);
  CHECK(function_keys == 1);
  CHECK(erk_devtools_enable(app, ERK_KEY_F12) == ERK_OK);
  CHECK(erk_devtools_enable(app, ERK_KEY_F12) == ERK_ERR_INVALID_ARGUMENT);
  CHECK(erk_app_input(app, &input) == ERK_OK);
  CHECK(function_keys == 1);
  /* A button of the host's own does the same. */
  CHECK(erk_devtools_toggle(app) == ERK_OK);
  CHECK(erk_off(app, f_subscription) == ERK_OK);

  /* Hot reload: the host's watcher says a file changed; a URL the page
   * never named is ignored. */
  uint32_t asked = 7;
  CHECK(erk_resource_changed(app, str("style.css"), &asked) == ERK_OK && asked == 0);

  /* A new document: the old ids are stale, and the subscription ended with
   * its node, its destroy called once. */
  CHECK(erk_load_html(app, str("<p>yeni</p>")) == ERK_OK);
  CHECK(erk_node_text(app, label, text, sizeof text, &len) == ERK_ERR_STALE_NODE);
  CHECK(counter.destroyed == 1);
  CHECK(erk_off(app, subscription) == ERK_ERR_NOT_FOUND);

  ErkString style = {NULL, 0};
  ErkNodeId root = ERK_NODE_NONE;
  CHECK(erk_document_root(app, &root) == ERK_OK);
  CHECK(erk_node_computed_style(app, root, &style) == ERK_ERR_NOT_FOUND);
  erk_string_free(style);

  CHECK(erk_app_destroy(app) == ERK_OK);
  CHECK(counter.destroyed == 1);

  /* An argument, not the environment: getenv is deprecated in the
   * Windows C runtime, an error with -Werror. */
  if (argc > 1 && strcmp(argv[1], "--window") == 0) {
    pumped_window();
  }

  if (failures != 0) {
    fprintf(stderr, "%d checks failed\n", failures);
    return 1;
  }
  printf("ok\n");
  return 0;
}
