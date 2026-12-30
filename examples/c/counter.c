/* counter.c: the bindings' README example in C, the same page in the same
 * 360 x 160 window, counting clicks on its button. It is the floor of the
 * host languages' memory measurement (M6.6, tests/hosts/memory.ps1): what
 * the page costs with nothing but Erk in the process.
 *
 *   counter              a window, drawn on the GPU where there is one
 *   counter --cpu        drawn on the CPU
 *   counter --gl         drawn through OpenGL
 *   counter --headless   no window: click the button, check the text
 *
 * CI builds it with -Werror and runs it headless on every platform. */

#include <stdio.h>
#include <string.h>

#include "erk.h"

static const char PAGE[] =
    "\n"
    "<body style=\"font-family: sans-serif; margin: 24px\">\n"
    "  <button id=\"send\">Gönder</button>\n"
    "  <p id=\"out\">Henüz gönderilmedi.</p>\n"
    "</body>\n";

static ErkStr str(const char *text) {
  ErkStr s = {text, strlen(text)};
  return s;
}

struct Counter {
  int clicks;
  ErkNodeId out;
};

static void sent(void *user_data, ErkApp *app, const ErkEvent *event) {
  (void)event;
  struct Counter *counter = user_data;
  counter->clicks++;
  char text[64];
  snprintf(text, sizeof text, "%d kez gönderildi.", counter->clicks);
  erk_node_set_text(app, counter->out, str(text));
}

static int failed(const char *what, ErkStatus status) {
  fprintf(stderr, "%s: status %d\n", what, (int)status);
  return 1;
}

int main(int argc, char **argv) {
  uint32_t flags = 0;
  int headless = 0;
  for (int i = 1; i < argc; i++) {
    if (strcmp(argv[i], "--cpu") == 0) {
      flags |= ERK_APP_CPU;
    } else if (strcmp(argv[i], "--gl") == 0) {
      flags |= ERK_APP_GL;
    } else if (strcmp(argv[i], "--headless") == 0) {
      headless = 1;
      flags |= ERK_APP_HEADLESS | ERK_APP_EMBEDDED_FONTS;
    } else {
      fprintf(stderr, "usage: counter [--cpu | --gl | --headless]\n");
      return 2;
    }
  }

  ErkConfig config;
  memset(&config, 0, sizeof config);
  config.struct_size = sizeof config;
  config.width = 360;
  config.height = 160;
  config.title = str("Merhaba Erk");
  config.flags = flags;
  ErkApp *app = NULL;
  ErkStatus status = erk_app_create(&config, &app);
  if (status != ERK_OK) {
    return failed("erk_app_create", status);
  }

  struct Counter counter = {0, ERK_NODE_NONE};
  ErkNodeId send = ERK_NODE_NONE;
  ErkSubscription subscription = 0;
  if ((status = erk_load_html(app, str(PAGE))) != ERK_OK ||
      (status = erk_query(app, ERK_NODE_NONE, str("#out"), &counter.out)) != ERK_OK ||
      (status = erk_query(app, ERK_NODE_NONE, str("#send"), &send)) != ERK_OK) {
    erk_app_destroy(app);
    return failed("the page", status);
  }
  if (counter.out == ERK_NODE_NONE || send == ERK_NODE_NONE) {
    erk_app_destroy(app);
    fprintf(stderr, "the page has no #send or #out\n");
    return 1;
  }
  status = erk_on(app, send, ERK_EVENT_CLICK, sent, &counter, NULL, &subscription);
  if (status != ERK_OK) {
    erk_app_destroy(app);
    return failed("erk_on", status);
  }
  status = erk_devtools_enable(app, ERK_KEY_F12);
  if (status != ERK_OK) {
    erk_app_destroy(app);
    return failed("erk_devtools_enable", status);
  }

  int result = 0;
  if (headless) {
    /* Click the middle of the button twice; the text counts both. */
    ErkBox box;
    memset(&box, 0, sizeof box);
    box.struct_size = sizeof box;
    ErkInput input;
    memset(&input, 0, sizeof input);
    input.struct_size = sizeof input;
    input.button = ERK_BUTTON_PRIMARY;
    if ((status = erk_app_tick(app, 1)) != ERK_OK ||
        (status = erk_node_box(app, send, &box)) != ERK_OK) {
      erk_app_destroy(app);
      return failed("the button's box", status);
    }
    input.x = box.x + box.width / 2;
    input.y = box.y + box.height / 2;
    for (int click = 0; click < 2; click++) {
      input.kind = ERK_INPUT_POINTER_DOWN;
      erk_app_input(app, &input);
      input.kind = ERK_INPUT_POINTER_UP;
      erk_app_input(app, &input);
    }
    char text[64];
    size_t len = 0;
    const char *want = "2 kez gönderildi.";
    status = erk_node_text(app, counter.out, text, sizeof text, &len);
    if (status != ERK_OK || len != strlen(want) || memcmp(text, want, len) != 0) {
      fprintf(stderr, "after two clicks the text is not \"%s\" (status %d)\n", want, (int)status);
      result = 1;
    } else {
      printf("ok\n");
    }
  } else if ((status = erk_app_run(app)) != ERK_OK) {
    result = failed("erk_app_run", status);
  }
  erk_app_destroy(app);
  return result;
}
