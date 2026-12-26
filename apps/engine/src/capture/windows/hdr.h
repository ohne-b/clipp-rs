/* Both capture sources deliver linear scRGB in packed FP16. swscale's packed-to-planar
 * conversion clamps values above 1.0 (80 nits). Unpack first, then let
 * FFmpeg's zscale do the gamut conversion and PQ transfer at full range. */
#include <intrin.h>
#include <libavfilter/buffersrc.h>
#include <libavutil/cpu.h>

typedef struct {
  AVFilterGraph *graph;
  AVFilterContext *input, *output;
  AVFrame *linear;
} Hdr;

static int open_hdr(Hdr *hdr, AVCodecContext *v, const AVFrame *src, int software) {
  int cpu[4];
  __cpuid(cpu, 1);
  if (!(cpu[2] & (1 << 29)) || !(av_get_cpu_flags() & AV_CPU_FLAG_AVX)) {
    av_log(NULL, AV_LOG_ERROR, "HDR capture requires F16C and AVX\n");
    return AVERROR(ENOSYS);
  }
  hdr->graph = avfilter_graph_alloc();
  hdr->linear = av_frame_alloc();
  if (!hdr->graph || !hdr->linear)
    return AVERROR(ENOMEM);
  hdr->graph->nb_threads = 4;
  hdr->linear->format = AV_PIX_FMT_GBRPF32LE;
  hdr->linear->width = src->width;
  hdr->linear->height = src->height;
  TRY(av_frame_get_buffer(hdr->linear, 0));
  char fit[192] = "";
  if (src->width != v->width || src->height != v->height)
    snprintf(fit, sizeof(fit),
             ",scale=%d:%d:force_original_aspect_ratio=decrease:force_divisible_by=2,"
             "pad=%d:%d:(ow-iw)/2:(oh-ih)/2",
             v->width, v->height, v->width, v->height);
  char graph[512];
  snprintf(graph, sizeof(graph),
           "buffer=video_size=%dx%d:pix_fmt=gbrpf32le:time_base=1/%d,"
           "zscale=pin=709:tin=linear:min=gbr:rin=full:p=2020:t=smpte2084:"
           "m=2020_ncl:r=limited:npl=80,format=yuv420p10le%s%s,buffersink",
           src->width, src->height, v->time_base.den, fit,
           software ? "" : ",format=p010le");
  TRY(avfilter_graph_parse_ptr(hdr->graph, graph, NULL, NULL, NULL));
  TRY(avfilter_graph_config(hdr->graph, NULL));
  for (unsigned i = 0; i < hdr->graph->nb_filters; ++i) {
    AVFilterContext *node = hdr->graph->filters[i];
    if (!strcmp(node->filter->name, "buffer"))
      hdr->input = node;
    if (!strcmp(node->filter->name, "buffersink"))
      hdr->output = node;
  }
  v->pix_fmt = software ? AV_PIX_FMT_YUV420P10LE : AV_PIX_FMT_P010LE;
  return hdr->input && hdr->output ? 0 : AVERROR(EINVAL);
}

static __m128 rgba(const uint16_t *pixel) {
  return _mm_cvtph_ps(_mm_loadl_epi64((const __m128i *)pixel));
}

static int convert_hdr(Hdr *hdr, const AVFrame *src, AVFrame *dst, int64_t pts) {
  AVFrame *f = hdr->linear;
  if (src->format != AV_PIX_FMT_RGBAF16LE || src->width < 4 || src->width != f->width ||
      src->height != f->height)
    return AVERROR(EINVAL);
  TRY(av_frame_make_writable(f));
  for (int y = 0; y < f->height; ++y) {
    const uint16_t *row = (const uint16_t *)(src->data[0] + y * src->linesize[0]);
    float *g = (float *)(f->data[0] + y * f->linesize[0]);
    float *b = (float *)(f->data[1] + y * f->linesize[1]);
    float *r = (float *)(f->data[2] + y * f->linesize[2]);
    // Overlap the last four pixels when width isn't a multiple of four.
    for (int x = 0; x < f->width; x += 4) {
      int at = FFMIN(x, f->width - 4);
      const uint16_t *p = row + 4 * at;
      __m128 red = rgba(p), green = rgba(p + 4);
      __m128 blue = rgba(p + 8), alpha = rgba(p + 12);
      _MM_TRANSPOSE4_PS(red, green, blue, alpha);
      _mm_storeu_ps(r + at, red);
      _mm_storeu_ps(g + at, green);
      _mm_storeu_ps(b + at, blue);
    }
  }
  f->pts = pts;
  TRY(av_buffersrc_add_frame_flags(hdr->input, f, AV_BUFFERSRC_FLAG_KEEP_REF));
  return av_buffersink_get_frame(hdr->output, dst);
}
