#pragma once
#include <stdbool.h>
#include <math.h>
enum Owner { UNKNOWN, ORIGINAL, SELF, OTHER };
enum Stage { PREP, REQUEST, ACTIVATING, FRONT_PENDING, ACTIVE_PENDING, OWNED, KEYED, STOPPED };
enum Event { SAMPLE, READY, ACTIVATE, KEY, INPUT, RESIGN, UNKEY, FOREIGN_KEY, UNSAFE, TIMEOUT, FINISH };
enum Action { NONE, ASK, SHOW, COMPLETE, FOCUS };
struct Reading { enum Owner owner; bool orig, self, alive, fresh, known; };
struct Gate { enum Stage stage; int rc; };
static inline bool valid_age(double since, double elapsed) {
 return isfinite(since) && since > 0 && isfinite(elapsed) && elapsed >= 0 && since > elapsed;
}
static inline int decide(struct Gate *g, enum Event e, struct Reading s) {
 if (g->stage==STOPPED) return NONE;
 int r=0;
 if(e==INPUT || s.fresh) r=83;
 else if(e==RESIGN) r=84;
 else if(e==UNKEY) r=85;
 else if(e==FOREIGN_KEY) r=86;
 else if(e==UNSAFE) r=87;
 else if(e==TIMEOUT) r=89;
 else if(!s.alive) r=81;
 else if(!s.known || s.owner==UNKNOWN) r=82;
 // Workspace ownership can change before AppKit announces activation.
 // Never show on a sample. The first loss of ownership is terminal.
 else if(e==SAMPLE && (g->stage==ACTIVATING || g->stage==FRONT_PENDING)
         && s.owner==SELF && !s.orig && !s.self) {
   g->stage=FRONT_PENDING; return NONE;
 }
 else if(!s.orig && !s.self) r=82;
 else if(s.owner==OTHER || s.orig==s.self || s.orig!=(s.owner==ORIGINAL)) r=88;
 else if(g->stage<=REQUEST && s.owner!=ORIGINAL) r=88;
 else if(g->stage>=FRONT_PENDING && s.owner!=SELF) r=84;
 else if(e==SAMPLE && g->stage>=ACTIVATING && g->stage<=ACTIVE_PENDING && s.owner==SELF) {
   g->stage=ACTIVE_PENDING; return NONE;
 }
 else if(e==READY && g->stage==PREP) { g->stage=REQUEST; return ASK; }
 else if(e==ACTIVATE && g->stage>=ACTIVATING && g->stage<=ACTIVE_PENDING && s.owner==SELF) {g->stage=OWNED;return SHOW;}
 else if(e==KEY && g->stage==OWNED) {g->stage=KEYED;return FOCUS;}
 else if(e==FINISH && g->stage==KEYED) {g->stage=STOPPED;return COMPLETE;}
 else if(e==SAMPLE) return NONE;
 else r=88;
 g->stage=STOPPED;g->rc=r;return NONE;
}
