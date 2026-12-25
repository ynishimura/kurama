/* A name lookup that never answers, preloaded into kurama by
 * tests/support/hanging_lookup.rs: the call hangs where a slow resolver would
 * keep it, and no resolver is asked. The names go to $KURAMA_FAKE_LOOKUP_LOG. */
#include <netdb.h>
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>

static int never_answer(const char *name, const char *service,
                        const struct addrinfo *hints, struct addrinfo **found) {
  (void)service, (void)hints, (void)found;
  const char *path = getenv("KURAMA_FAKE_LOOKUP_LOG");
  FILE *log = path ? fopen(path, "a") : NULL;
  if (log) {
    fprintf(log, "%s\n", name ? name : "");
    fclose(log);
  }
  while (pause())
    ;
  return EAI_AGAIN;
}

#ifdef __APPLE__
__attribute__((used, section("__DATA,__interpose"))) static const struct {
  const void *replacement;
  const void *replaced;
} INTERPOSED = {(const void *)never_answer, (const void *)getaddrinfo};
#else
int getaddrinfo(const char *name, const char *service,
                const struct addrinfo *hints, struct addrinfo **found) {
  return never_answer(name, service, hints, found);
}
#endif
