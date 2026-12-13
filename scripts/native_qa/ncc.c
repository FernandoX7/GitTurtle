/* ncc.c: zero-mean normalized cross-correlation of grayscale templates over a grayscale frame.
   Built on demand by privacy.py into a cache directory outside the repository.
   usage: ncc [--threads N] FRAME.raw W H THRESH TPL1.raw TW1 TH1 [TPL2.raw TW2 TH2 ...]
   (also honors NCC_THREADS when --threads is omitted; defaults to 1 thread).
   prints, per template: "tpl <i> best <|ncc|> <x> <y> sign <+/-> hits <n>" and up to 20 "hit <x> <y> <ncc>"
   lines (|ncc| >= THRESH, non-maximum suppressed by template size). Flat windows (stddev < 4) are skipped;
   privacy.py's pure-Python engine implements the same rules.

   Exact pruning invariant (both + and - polarities):
   Template rows are visited in descending L2-energy order. After row k, let acc_k be the partial
   zero-mean dot product over visited rows, rem_e2[k] the squared L2 norm of unvisited template rows,
   and rem_var_k <= var the exact variance of unvisited window rows (from O(1) horizontal row prefix sums
   HS/HQ when W <= 65535, else var). By two-sided Cauchy-Schwarz, any window with |ncc| >= THRESH must
   satisfy |acc_k| + sqrt(rem_var_k * rem_e2[k]) >= THRESH * sigma * tnorm. We prune only when
   gap = need_sigma - |acc_k| > 0 and (rem_var_k + eps_var) * rem_e2[k] < gap * gap, with a conservative
   FP safety cushion covering -ffast-math / float row accumulation. Unpruned windows near or above THRESH
   are refined in exact double precision so hit detection and NMS match ncc_python identically. */
#include <limits.h>
#include <math.h>
#include <pthread.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static unsigned char *load_bytes(const char *path, size_t n) {
  FILE *f = fopen(path, "rb");
  if (!f) { perror(path); exit(2); }
  unsigned char *b = malloc(n);
  if (!b || fread(b, 1, n, f) != n) { fprintf(stderr, "short %s\n", path); exit(2); }
  fclose(f);
  return b;
}

typedef struct {
  int row;
  double energy;
} RowOrder;

static int cmp_row_desc(const void *a, const void *b) {
  double ea = ((const RowOrder *)a)->energy;
  double eb = ((const RowOrder *)b)->energy;
  if (eb > ea) return 1;
  if (eb < ea) return -1;
  return ((const RowOrder *)a)->row - ((const RowOrder *)b)->row;
}

typedef struct {
  int x, y;
  double c;
} RawHit;

typedef struct {
  double best;
  int bx, by, bs;
  RawHit *hits;
  size_t nhits, cap;
} StripResult;

typedef struct {
  int index;
  const char *path;
  int tw, thh;
  size_t n;
  double tn;
  double need_slope;
  double eps_const;
  double refine_slope;
  int can_prune;
  double *Td;
  float *T_sorted;
  int *row_idx;
  double *row_tsum;
  double *rem_e2;
  int nstrips;
  StripResult *strips;
} TemplateJob;

typedef struct {
  int tpl_idx;
  int strip_idx;
  int y0, y1;
} WorkItem;

typedef struct {
  int W, H;
  double th;
  const double *S;
  const double *Q;
  const uint32_t *HS;
  const uint32_t *HQ;
  int use_h32;
  const float *Ff;
  TemplateJob *jobs;
  WorkItem *items;
  int nitems;
  int next_item;
  pthread_mutex_t mu;
} SharedCtx;

static void push_raw_hit(StripResult *sr, int x, int y, double c) {
  if (sr->nhits == sr->cap) {
    size_t ncap = sr->cap ? sr->cap * 2 : 64;
    RawHit *nh = realloc(sr->hits, ncap * sizeof(RawHit));
    if (!nh) { fprintf(stderr, "out of memory\n"); exit(2); }
    sr->hits = nh;
    sr->cap = ncap;
  }
  sr->hits[sr->nhits].x = x;
  sr->hits[sr->nhits].y = y;
  sr->hits[sr->nhits].c = c;
  sr->nhits++;
}

static void prep_template(TemplateJob *job, double th) {
  int tw = job->tw, thh = job->thh;
  size_t n = (size_t)tw * (size_t)thh;
  job->n = n;
  unsigned char *Tb = load_bytes(job->path, n);
  double *Td = malloc(sizeof(double) * n);
  RowOrder *ro = malloc(sizeof(RowOrder) * (size_t)thh);
  float *T_sorted = malloc(sizeof(float) * n);
  int *row_idx = malloc(sizeof(int) * (size_t)thh);
  double *row_tsum = malloc(sizeof(double) * (size_t)thh);
  double *rem_e2 = malloc(sizeof(double) * (size_t)thh);
  if (!Td || !ro || !T_sorted || !row_idx || !row_tsum || !rem_e2) {
    fprintf(stderr, "out of memory\n");
    exit(2);
  }

  double m = 0.0;
  for (size_t i = 0; i < n; i++) m += (double)Tb[i];
  m /= (double)n;
  double tv = 0.0;
  for (int r = 0; r < thh; r++) {
    double e = 0.0;
    for (int c = 0; c < tw; c++) {
      double v = (double)Tb[(size_t)r * (size_t)tw + (size_t)c] - m;
      Td[(size_t)r * (size_t)tw + (size_t)c] = v;
      e += v * v;
    }
    ro[r].row = r;
    ro[r].energy = e;
    tv += e;
  }
  qsort(ro, (size_t)thh, sizeof(RowOrder), cmp_row_desc);

  double tn = sqrt(tv);
  double rem = tv;
  for (int k = 0; k < thh; k++) {
    int r = ro[k].row;
    row_idx[k] = r;
    double rs = 0.0;
    for (int c = 0; c < tw; c++) {
      float vf = (float)Td[(size_t)r * (size_t)tw + (size_t)c];
      T_sorted[(size_t)k * (size_t)tw + (size_t)c] = vf;
      rs += (double)vf;
    }
    row_tsum[k] = rs;
    rem -= ro[k].energy;
    if (rem < 0.0) rem = 0.0;
    rem_e2[k] = rem;
  }

  /* Conservative safety margin covering float row dot accumulation under -ffast-math. */
  double eps_const = (double)tw * 1.2e-7 * 255.0 * sqrt((double)n) * tn;
  double need_slope = (th - 1e-4) * tn;
  double refine_slope = (th - 1e-3) * tn;

  job->tn = tn;
  job->need_slope = need_slope;
  job->eps_const = eps_const;
  job->refine_slope = refine_slope;
  job->can_prune = (th > 1e-4 && need_slope > 0.0);
  job->Td = Td;
  job->T_sorted = T_sorted;
  job->row_idx = row_idx;
  job->row_tsum = row_tsum;
  job->rem_e2 = rem_e2;

  free(ro);
  free(Tb);
}

static void scan_strip(const SharedCtx *ctx, const TemplateJob *job, StripResult *sr, int y0, int y1) {
  int W = ctx->W;
  int tw = job->tw, thh = job->thh;
  size_t n = job->n;
  double tn = job->tn;
  double th = ctx->th;
  double need_slope = job->need_slope;
  double eps_const = job->eps_const;
  double refine_slope = job->refine_slope;
  int can_prune = job->can_prune;
  const double * restrict S = ctx->S;
  const double * restrict Q = ctx->Q;
  const uint32_t * restrict HS = ctx->HS;
  const uint32_t * restrict HQ = ctx->HQ;
  int use_h32 = ctx->use_h32;
  const float * restrict Ff = ctx->Ff;
  const double * restrict Td = job->Td;
  const float * restrict T_sorted = job->T_sorted;
  const int * restrict row_idx = job->row_idx;
  const double * restrict row_tsum = job->row_tsum;
  const double * restrict rem_e2 = job->rem_e2;

  size_t stride = (size_t)W + 1;
  double inv_n = 1.0 / (double)n;
  double flat_var = 16.0 * (double)n;
  double best = 0.0;
  int bx = -1, by = -1, bs = 0;

  for (int y = y0; y < y1; y++) {
    const double * restrict s0 = S + (size_t)y * stride;
    const double * restrict s1 = S + (size_t)(y + thh) * stride;
    const double * restrict q0 = Q + (size_t)y * stride;
    const double * restrict q1 = Q + (size_t)(y + thh) * stride;
    for (int x = 0; x + tw <= W; x++) {
      double s = s1[x + tw] - s1[x] - s0[x + tw] + s0[x];
      double q = q1[x + tw] - q1[x] - q0[x + tw] + q0[x];
      double var = q - s * s * inv_n;
      if (var < flat_var) continue;
      double sigma = sqrt(var);
      double mu = s * inv_n;
      double mu2_tw = mu * mu * (double)tw;
      double two_mu = 2.0 * mu;
      double need_sigma = need_slope * sigma - eps_const;
      double rem_var = var;
      double eps_var = 1e-4 * var;
      double acc = 0.0;
      int pruned = 0;

      for (int k = 0; k < thh; k++) {
        size_t ry = (size_t)(y + row_idx[k]);
        const float * restrict fr = Ff + ry * (size_t)W + (size_t)x;
        const float * restrict tr = T_sorted + (size_t)k * (size_t)tw;
        float r = 0.0f;
        for (int tx = 0; tx < tw; tx++) r += fr[tx] * tr[tx];
        acc += (double)r - mu * row_tsum[k];
        if (can_prune && k + 1 < thh) {
          if (use_h32) {
            size_t hbase = ry * stride + (size_t)x;
            double row_s = (double)(HS[hbase + (size_t)tw] - HS[hbase]);
            double row_q = (double)(HQ[hbase + (size_t)tw] - HQ[hbase]);
            double row_var = row_q - two_mu * row_s + mu2_tw;
            if (row_var > 0.0) rem_var -= row_var;
          }
          /* Two-sided Cauchy-Schwarz check: preserves both + and - polarity matches. */
          double gap = need_sigma - fabs(acc);
          if (gap > 0.0) {
            double rv = rem_var > 0.0 ? rem_var : 0.0;
            if ((rv + eps_var) * rem_e2[k] < gap * gap) {
              pruned = 1;
              break;
            }
          }
        }
      }
      if (pruned) continue;

      /* Refine unpruned candidates near or above threshold in exact double precision. */
      if (fabs(acc) >= refine_slope * sigma - 2.0 * eps_const) {
        double dacc = 0.0;
        for (int r = 0; r < thh; r++) {
          const float * restrict fr = Ff + (size_t)(y + r) * (size_t)W + (size_t)x;
          const double * restrict trd = Td + (size_t)r * (size_t)tw;
          double rsum = 0.0;
          for (int tx = 0; tx < tw; tx++) rsum += (double)fr[tx] * trd[tx];
          dacc += rsum;
        }
        acc = dacc;
      }

      double c = acc / (sigma * tn);
      double ac = fabs(c);
      if (ac > best) { best = ac; bx = x; by = y; bs = c < 0.0; }
      if (ac >= th) push_raw_hit(sr, x, y, c);
    }
  }
  sr->best = best;
  sr->bx = bx;
  sr->by = by;
  sr->bs = bs;
}

static void *worker_main(void *arg) {
  SharedCtx *ctx = (SharedCtx *)arg;
  for (;;) {
    pthread_mutex_lock(&ctx->mu);
    int pos = ctx->next_item++;
    pthread_mutex_unlock(&ctx->mu);
    if (pos >= ctx->nitems) break;
    WorkItem it = ctx->items[pos];
    TemplateJob *job = &ctx->jobs[it.tpl_idx];
    scan_strip(ctx, job, &job->strips[it.strip_idx], it.y0, it.y1);
  }
  return NULL;
}

static int parse_positive_int(const char *s) {
  if (!s || !s[0]) return -1;
  char *end = NULL;
  long v = strtol(s, &end, 10);
  if (!end || *end != '\0' || v <= 0 || v > INT_MAX) return -1;
  return (int)v;
}

int main(int argc, char **argv) {
  int nthreads = 1;
  int argi = 1;
  if (argi < argc && strcmp(argv[argi], "--threads") == 0) {
    if (argi + 1 >= argc) { fprintf(stderr, "missing value for --threads\n"); return 2; }
    nthreads = parse_positive_int(argv[argi + 1]);
    if (nthreads <= 0) { fprintf(stderr, "bad --threads\n"); return 2; }
    argi += 2;
  } else {
    const char *env = getenv("NCC_THREADS");
    if (env && env[0]) {
      int parsed = parse_positive_int(env);
      if (parsed > 0) nthreads = parsed;
    }
  }

  int rem_args = argc - argi;
  if (rem_args < 7 || (rem_args - 4) % 3) {
    fprintf(stderr, "usage: ncc [--threads N] FRAME W H THRESH TPL TW TH ...\n");
    return 2;
  }
  const char *frame_path = argv[argi];
  int W = parse_positive_int(argv[argi + 1]);
  int H = parse_positive_int(argv[argi + 2]);
  double th = atof(argv[argi + 3]);
  if (W <= 0 || H <= 0) { fprintf(stderr, "bad frame size\n"); return 2; }

  size_t npix = (size_t)W * (size_t)H;
  unsigned char *F = load_bytes(frame_path, npix);
  size_t stride = (size_t)W + 1;
  double *S = calloc(stride * ((size_t)H + 1), sizeof(double));
  double *Q = calloc(stride * ((size_t)H + 1), sizeof(double));
  float *Ff = malloc(sizeof(float) * npix);
  /* 65535 * 255^2 = 4,261,412,625 < UINT32_MAX, so uint32_t row sums never overflow. */
  int use_h32 = (W <= 65535);
  uint32_t *HS = use_h32 ? malloc(sizeof(uint32_t) * stride * (size_t)H) : NULL;
  uint32_t *HQ = use_h32 ? malloc(sizeof(uint32_t) * stride * (size_t)H) : NULL;
  if (!S || !Q || !Ff || (use_h32 && (!HS || !HQ))) { fprintf(stderr, "out of memory\n"); return 2; }

  for (int y = 0; y < H; y++) {
    uint32_t rs32 = 0, rq32 = 0;
    double rs = 0.0, rq = 0.0;
    const unsigned char *frow = F + (size_t)y * (size_t)W;
    float *ffrow = Ff + (size_t)y * (size_t)W;
    const double *sprev = S + (size_t)y * stride;
    double *scur = S + (size_t)(y + 1) * stride;
    const double *qprev = Q + (size_t)y * stride;
    double *qcur = Q + (size_t)(y + 1) * stride;
    uint32_t *hsrow = use_h32 ? HS + (size_t)y * stride : NULL;
    uint32_t *hqrow = use_h32 ? HQ + (size_t)y * stride : NULL;
    if (use_h32) { hsrow[0] = 0; hqrow[0] = 0; }
    for (int x = 0; x < W; x++) {
      uint32_t u = frow[x];
      ffrow[x] = (float)u;
      if (use_h32) {
        rs32 += u;
        rq32 += u * u;
        hsrow[x + 1] = rs32;
        hqrow[x + 1] = rq32;
        scur[x + 1] = sprev[x + 1] + (double)rs32;
        qcur[x + 1] = qprev[x + 1] + (double)rq32;
      } else {
        double v = (double)u;
        rs += v;
        rq += v * v;
        scur[x + 1] = sprev[x + 1] + rs;
        qcur[x + 1] = qprev[x + 1] + rq;
      }
    }
  }
  free(F);

  int ntpl = (rem_args - 4) / 3;
  TemplateJob *jobs = calloc((size_t)ntpl, sizeof(TemplateJob));
  if (!jobs) { fprintf(stderr, "out of memory\n"); return 2; }

  int total_items = 0;
  for (int k = 0; k < ntpl; k++) {
    int a = argi + 4 + k * 3;
    jobs[k].index = k;
    jobs[k].path = argv[a];
    jobs[k].tw = parse_positive_int(argv[a + 1]);
    jobs[k].thh = parse_positive_int(argv[a + 2]);
    if (jobs[k].tw <= 0 || jobs[k].thh <= 0) { fprintf(stderr, "bad template size\n"); return 2; }
    prep_template(&jobs[k], th);
    int ymax = (jobs[k].tn > 0.0 && jobs[k].thh <= H && jobs[k].tw <= W) ? (H - jobs[k].thh + 1) : 0;
    int strips = 0;
    if (ymax > 0) {
      if (nthreads <= 1) {
        strips = 1;
      } else {
        int strip_h = 128;
        strips = (ymax + strip_h - 1) / strip_h;
        if (strips < nthreads && ymax >= nthreads) strips = nthreads;
      }
      jobs[k].strips = calloc((size_t)strips, sizeof(StripResult));
      if (!jobs[k].strips) { fprintf(stderr, "out of memory\n"); return 2; }
    }
    jobs[k].nstrips = strips;
    total_items += strips;
  }

  WorkItem *items = total_items > 0 ? malloc(sizeof(WorkItem) * (size_t)total_items) : NULL;
  if (total_items > 0 && !items) { fprintf(stderr, "out of memory\n"); return 2; }

  /* Schedule largest templates first to minimize multi-thread tail latency. */
  int *order = malloc(sizeof(int) * (size_t)ntpl);
  if (!order) { fprintf(stderr, "out of memory\n"); return 2; }
  for (int k = 0; k < ntpl; k++) order[k] = k;
  for (int i = 1; i < ntpl; i++) {
    int key = order[i];
    size_t karea = jobs[key].n;
    int j = i - 1;
    while (j >= 0 && jobs[order[j]].n < karea) { order[j + 1] = order[j]; j--; }
    order[j + 1] = key;
  }

  int wi = 0;
  for (int oi = 0; oi < ntpl; oi++) {
    int k = order[oi];
    int strips = jobs[k].nstrips;
    if (strips <= 0) continue;
    int ymax = H - jobs[k].thh + 1;
    for (int s = 0; s < strips; s++) {
      items[wi].tpl_idx = k;
      items[wi].strip_idx = s;
      items[wi].y0 = (int)((long long)ymax * s / strips);
      items[wi].y1 = (int)((long long)ymax * (s + 1) / strips);
      wi++;
    }
  }
  free(order);

  SharedCtx ctx = { W, H, th, S, Q, HS, HQ, use_h32, Ff, jobs, items, total_items, 0, PTHREAD_MUTEX_INITIALIZER };
  int workers = nthreads < total_items ? nthreads : total_items;
  if (workers <= 1) {
    for (int i = 0; i < total_items; i++) {
      WorkItem it = items[i];
      TemplateJob *job = &jobs[it.tpl_idx];
      scan_strip(&ctx, job, &job->strips[it.strip_idx], it.y0, it.y1);
    }
  } else {
    pthread_t *tids = malloc(sizeof(pthread_t) * (size_t)workers);
    if (!tids) { fprintf(stderr, "out of memory\n"); return 2; }
    for (int t = 0; t < workers; t++) {
      if (pthread_create(&tids[t], NULL, worker_main, &ctx) != 0) {
        fprintf(stderr, "pthread_create failed\n");
        return 2;
      }
    }
    for (int t = 0; t < workers; t++) pthread_join(tids[t], NULL);
    free(tids);
  }
  pthread_mutex_destroy(&ctx.mu);

  /* Merge strips in strict row-major order and emit deterministic tpl 0..ntpl-1 output. */
  int cap = 4096;
  int *hx = malloc(sizeof(int) * (size_t)cap);
  int *hy = malloc(sizeof(int) * (size_t)cap);
  double *hv = malloc(sizeof(double) * (size_t)cap);
  if (!hx || !hy || !hv) { fprintf(stderr, "out of memory\n"); return 2; }

  for (int k = 0; k < ntpl; k++) {
    TemplateJob *job = &jobs[k];
    double best = 0.0;
    int bx = -1, by = -1, bs = 0, nh = 0;
    int tw = job->tw, thh = job->thh;
    for (int s = 0; s < job->nstrips; s++) {
      StripResult *sr = &job->strips[s];
      if (sr->best > best) { best = sr->best; bx = sr->bx; by = sr->by; bs = sr->bs; }
      for (size_t hi = 0; hi < sr->nhits; hi++) {
        int x = sr->hits[hi].x, y = sr->hits[hi].y;
        double c = sr->hits[hi].c, ac = fabs(c);
        int merged = 0;
        for (int j = 0; j < nh; j++) {
          if (abs(hx[j] - x) < tw && abs(hy[j] - y) < thh) {
            merged = 1;
            if (ac > fabs(hv[j])) { hx[j] = x; hy[j] = y; hv[j] = c; }
            break;
          }
        }
        if (!merged && nh < cap) { hx[nh] = x; hy[nh] = y; hv[nh] = c; nh++; }
      }
      free(sr->hits);
    }
    printf("tpl %d best %.4f %d %d sign %c hits %d\n", k, best, bx, by, bs ? '-' : '+', nh);
    for (int j = 0; j < nh && j < 20; j++) printf("hit %d %d %.4f\n", hx[j], hy[j], hv[j]);
    free(job->strips);
    free(job->Td);
    free(job->T_sorted);
    free(job->row_idx);
    free(job->row_tsum);
    free(job->rem_e2);
  }

  free(hx); free(hy); free(hv);
  free(items); free(jobs);
  free(HS); free(HQ); free(Ff); free(Q); free(S);
  return 0;
}
