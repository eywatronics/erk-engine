/* b21.c: B21 from C (M6 plan, "Ölçüm: B21"), the floor the bindings are
 * measured against. A windowless app gets B1's page built by the host:
 * 2000 rows of a div and four spans of text, 10 000 elements, on an empty
 * body under B1's style. Twice: by single calls (create, set the text or
 * an attribute, append: 16 a row, 32 000 in all) and by one erk_apply of
 * the same 32 000 changes, the batch made inside the time, as a host makes
 * it. Each way runs 3 times to warm up, then `runs` times (20 by default);
 * it prints the median and the 95th percentile, and checks the page after
 * every run.
 *
 *   b21 [runs]
 *
 * An example, not engine code: it reads the clock, which the core never
 * does. Python, Go and Node do the same in bindings/<language>/bench. */

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#include "erk.h"

#define ROWS 2000
#define PER_ROW 16
#define CALLS (ROWS * PER_ROW)
#define WARM_UP 3
/* The last row's first text, written out: not read from the table the
 * page is built from, which a mistake there would change too. */
#define LAST_TEXT "satır 1999"

static const char *const PAGE =
    "<style>body { margin: 0; font-family: 'Noto Sans'; font-size: 12px } "
    ".row { display: flex; gap: 4px } .on { color: #dc2626 }</style><body>";
static const char *const WORDS[3] = {"bir", "iki", "üç"};

static ErkStr str(const char *text) {
  ErkStr s = {text, strlen(text)};
  return s;
}

static double now_ms(void) {
  struct timespec ts;
  timespec_get(&ts, TIME_UTC);
  return (double)ts.tv_sec * 1e3 + (double)ts.tv_nsec / 1e6;
}

static int failed(ErkStatus status, const char *what) {
  if (status != ERK_OK) {
    fprintf(stderr, "%s: status %d\n", what, (int)status);
    return 1;
  }
  return 0;
}

/* Row i's first text, "satır i", and its id, "si". */
static char texts[ROWS][16];
static char ids[ROWS][8];

static ErkStatus empty_body(ErkApp *app, ErkNodeId *body) {
  ErkStatus status = erk_load_html(app, str(PAGE));
  if (status != ERK_OK) {
    return status;
  }
  return erk_query(app, ERK_NODE_NONE, str("body"), body);
}

static ErkStatus by_calls(ErkApp *app, ErkNodeId body) {
  ErkStatus status = ERK_OK;
  for (int i = 0; i < ROWS && status == ERK_OK; i++) {
    ErkNodeId row, span;
    if ((status = erk_node_create(app, str("div"), &row)) != ERK_OK ||
        (status = erk_node_set_attr(app, row, str("class"), str("row"))) != ERK_OK ||
        (status = erk_node_append(app, body, row)) != ERK_OK) {
      break;
    }
    for (int j = 0; j < 4 && status == ERK_OK; j++) {
      ErkStr text = j == 0 ? str(texts[i]) : str(WORDS[j - 1]);
      if ((status = erk_node_create(app, str("span"), &span)) != ERK_OK ||
          (status = erk_node_set_text(app, span, text)) != ERK_OK ||
          (status = erk_node_append(app, row, span)) != ERK_OK) {
        break;
      }
      if (j == 0) {
        status = erk_node_set_attr(app, span, str("id"), str(ids[i]));
      }
    }
  }
  return status;
}

static ErkMutation change(uint32_t kind, ErkNodeId node, ErkNodeId parent, const char *name,
                          const char *value) {
  ErkMutation m;
  memset(&m, 0, sizeof m);
  m.struct_size = sizeof m;
  m.kind = kind;
  m.node = node;
  m.parent = parent;
  m.before = ERK_NODE_NONE;
  m.name = name ? str(name) : str("");
  m.value = value ? str(value) : str("");
  return m;
}

static ErkStatus by_apply(ErkApp *app, ErkNodeId body, ErkMutation *batch) {
  size_t n = 0;
  for (int i = 0; i < ROWS; i++) {
    ErkNodeId row = ERK_NEW_NODE + n;
    batch[n++] = change(ERK_MUTATION_CREATE_ELEMENT, 0, 0, NULL, "div");
    batch[n++] = change(ERK_MUTATION_SET_ATTR, row, 0, "class", "row");
    batch[n++] = change(ERK_MUTATION_APPEND, row, body, NULL, NULL);
    for (int j = 0; j < 4; j++) {
      ErkNodeId span = ERK_NEW_NODE + n;
      batch[n++] = change(ERK_MUTATION_CREATE_ELEMENT, 0, 0, NULL, "span");
      batch[n++] = change(ERK_MUTATION_SET_TEXT, span, 0, NULL, j == 0 ? texts[i] : WORDS[j - 1]);
      batch[n++] = change(ERK_MUTATION_APPEND, span, row, NULL, NULL);
      if (j == 0) {
        batch[n++] = change(ERK_MUTATION_SET_ATTR, span, 0, "id", ids[i]);
      }
    }
  }
  return erk_apply(app, batch, n, NULL, NULL);
}

/* The page is B1's: 2000 rows of four spans, the last row's first span
 * "satır 1999". */
static int page_is_b1(ErkApp *app) {
  size_t rows = 0, spans = 0;
  ErkNodeId last;
  char text[32];
  size_t len = 0;
  /* With no room, the count alone. */
  if (erk_query_all(app, ERK_NODE_NONE, str(".row"), NULL, 0, &rows) != ERK_ERR_BUFFER_TOO_SMALL ||
      erk_query_all(app, ERK_NODE_NONE, str(".row > span"), NULL, 0, &spans) !=
          ERK_ERR_BUFFER_TOO_SMALL ||
      failed(erk_query(app, ERK_NODE_NONE, str("#s1999"), &last), "the last span") ||
      failed(erk_node_text(app, last, text, sizeof text, &len), "its text")) {
    fprintf(stderr, "not B1's page\n");
    return 0;
  }
  if (rows != ROWS || spans != 4 * ROWS || len != strlen(LAST_TEXT) ||
      memcmp(text, LAST_TEXT, len) != 0) {
    fprintf(stderr, "not B1's page: %zu rows, %zu spans, last text %.*s\n", rows, spans, (int)len,
            text);
    return 0;
  }
  return 1;
}

static int compare(const void *a, const void *b) {
  double x = *(const double *)a, y = *(const double *)b;
  return (x > y) - (x < y);
}

static int measure(ErkApp *app, const char *name, int runs, ErkMutation *batch) {
  double *times = malloc(sizeof(double) * (size_t)runs);
  if (!times) {
    return 1;
  }
  for (int run = 0; run < WARM_UP + runs; run++) {
    ErkNodeId body;
    if (failed(empty_body(app, &body), "the empty page")) {
      free(times);
      return 1;
    }
    double start = now_ms();
    ErkStatus status = batch ? by_apply(app, body, batch) : by_calls(app, body);
    double took = now_ms() - start;
    if (failed(status, name) || !page_is_b1(app)) {
      free(times);
      return 1;
    }
    if (run >= WARM_UP) {
      times[run - WARM_UP] = took;
    }
  }
  qsort(times, (size_t)runs, sizeof(double), compare);
  double median = times[runs / 2];
  double p95 = times[(runs * 95 + 99) / 100 - 1];
  printf("B21 C %-6s median %8.2f ms  p95 %8.2f ms  %6.0f ns a change  (%d runs)\n", name, median,
         p95, median * 1e6 / CALLS, runs);
  free(times);
  return 0;
}

int main(int argc, char **argv) {
  int runs = argc > 1 ? atoi(argv[1]) : 20;
  if (runs < 1) {
    fprintf(stderr, "usage: b21 [runs]\n");
    return 2;
  }
  for (int i = 0; i < ROWS; i++) {
    snprintf(texts[i], sizeof texts[i], "satır %d", i);
    snprintf(ids[i], sizeof ids[i], "s%d", i);
  }
  ErkConfig config;
  memset(&config, 0, sizeof config);
  config.struct_size = sizeof config;
  config.width = 800;
  config.height = 600;
  config.flags = ERK_APP_HEADLESS | ERK_APP_EMBEDDED_FONTS;
  ErkApp *app = NULL;
  if (failed(erk_app_create(&config, &app), "erk_app_create")) {
    return 1;
  }
  ErkMutation *batch = malloc(sizeof(ErkMutation) * CALLS);
  int result = !batch || measure(app, "calls", runs, NULL) || measure(app, "apply", runs, batch);
  free(batch);
  if (failed(erk_app_destroy(app), "erk_app_destroy")) {
    result = 1;
  }
  return result;
}
