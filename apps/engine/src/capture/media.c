/* The public FFmpeg types stay on this side of the ABI. Rust owns timing and
 * worker lifetime. */
#include <libavcodec/avcodec.h>
#include <libavfilter/avfilter.h>
#include <libavfilter/buffersink.h>
#include <libavformat/avformat.h>
#include <libavutil/opt.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

#define API __declspec(dllexport)
#define TRY(op)                                                                \
  do {                                                                         \
    int r_ = (op);                                                             \
    if (r_ < 0)                                                                \
      return r_;                                                               \
  } while (0)
typedef struct {
  AVFilterGraph *graph;
  AVFilterContext *sink;
} Source;
typedef struct {
  AVFormatContext *out;
  AVCodecContext *video, *audio;
  AVStream *vstream, *astream;
  AVPacket *packet;
  AVFrame *audio_frame;
} Writer;

API void media_error(int code, char *message, size_t size) {
  av_strerror(code, message, size);
}

API int media_source(const char *description, Source **out) {
  av_log_set_level(AV_LOG_WARNING);
  Source *src = av_mallocz(sizeof(*src));
  if (!src || !(src->graph = avfilter_graph_alloc()))
    return AVERROR(ENOMEM);
  AVFilterInOut *inputs = NULL, *outputs = NULL;
  TRY(avfilter_graph_parse2(src->graph, description, &inputs, &outputs));
  if (inputs || !outputs || outputs->next)
    return AVERROR(EINVAL);
  TRY(avfilter_graph_create_filter(&src->sink,
                                   avfilter_get_by_name("buffersink"), "frames",
                                   NULL, NULL, src->graph));
  TRY(avfilter_link(outputs->filter_ctx, outputs->pad_idx, src->sink, 0));
  avfilter_inout_free(&outputs);
  TRY(avfilter_graph_config(src->graph, NULL));
  *out = src;
  return 0;
}

API int media_next(Source *src, AVFrame **out) {
  AVFrame *frame = av_frame_alloc();
  if (!frame)
    return AVERROR(ENOMEM);
  int result = av_buffersink_get_frame(src->sink, frame);
  if (result < 0)
    av_frame_free(&frame);
  *out = frame;
  return result == AVERROR(EAGAIN) ? 1 : result;
}
API int media_next_timed(Source *src, AVFrame **out, int64_t *time_us) {
  int result = media_next(src, out);
  if (result == 0)
    *time_us = av_rescale_q((*out)->pts, av_buffersink_get_time_base(src->sink),
                            AV_TIME_BASE_Q);
  return result;
}
API void media_release(AVFrame *frame) { av_frame_free(&frame); }

static int stream_for(Writer *w, AVCodecContext *encoder, AVStream **stream) {
  if (!(*stream = avformat_new_stream(w->out, NULL)))
    return AVERROR(ENOMEM);
  (*stream)->time_base = encoder->time_base;
  return avcodec_parameters_from_context((*stream)->codecpar, encoder);
}

API int media_writer(AVFrame *sample, const char *name, int fps, int kbps,
                     int audio, Writer **output) {
  Writer *w = av_mallocz(sizeof(*w));
  if (!w || !(w->packet = av_packet_alloc()))
    return AVERROR(ENOMEM);
  TRY(avformat_alloc_output_context2(&w->out, NULL, "hls", "current.m3u8"));
  const AVCodec *codec = avcodec_find_encoder_by_name(name);
  if (!codec)
    return AVERROR_ENCODER_NOT_FOUND;
  AVCodecContext *v = w->video = avcodec_alloc_context3(codec);
  if (!v)
    return AVERROR(ENOMEM);
  v->time_base = (AVRational){1, fps};
  v->framerate = (AVRational){fps, 1};
  v->width = sample->width;
  v->height = sample->height;
  v->pix_fmt = sample->format;
  if (sample->hw_frames_ctx &&
      !(v->hw_frames_ctx = av_buffer_ref(sample->hw_frames_ctx)))
    return AVERROR(ENOMEM);
  v->bit_rate = v->rc_max_rate = v->rc_buffer_size = kbps * 1000;
  v->gop_size = fps;
  v->max_b_frames = 0;
  v->flags |= AV_CODEC_FLAG_CLOSED_GOP;
  v->color_trc = AVCOL_TRC_BT709;
  v->color_primaries = AVCOL_PRI_BT709;
  v->colorspace = AVCOL_SPC_BT709;
  AVDictionary *opts = NULL;
  if (!strcmp(name, "h264_nvenc")) {
    av_dict_set(&opts, "preset", "p3", 0);
    av_dict_set(&opts, "tune", "ll", 0);
    av_dict_set(&opts, "zerolatency", "1", 0);
    av_dict_set(&opts, "forced-idr", "1", 0);
  } else if (!strcmp(name, "libx264")) {
    av_dict_set(&opts, "preset", "ultrafast", 0);
    av_dict_set(&opts, "tune", "zerolatency", 0);
    v->thread_count = 4;
  } else if (!strcmp(name, "h264_qsv")) {
    av_dict_set(&opts, "preset", "veryfast", 0);
    av_dict_set(&opts, "async_depth", "2", 0);
  } else if (!strcmp(name, "h264_amf")) {
    av_dict_set(&opts, "quality", "speed", 0);
    av_dict_set(&opts, "usage", "lowlatency", 0);
  }
  TRY(avcodec_open2(v, codec, &opts));
  av_dict_free(&opts);
  TRY(stream_for(w, v, &w->vstream));
  w->vstream->avg_frame_rate = v->framerate;
  if (audio) {
    const AVCodec *aac = avcodec_find_encoder_by_name("aac");
    if (!aac)
      return AVERROR_ENCODER_NOT_FOUND;
    AVCodecContext *a = w->audio = avcodec_alloc_context3(aac);
    if (!a)
      return AVERROR(ENOMEM);
    a->sample_rate = 48000;
    a->sample_fmt = AV_SAMPLE_FMT_FLTP;
    a->bit_rate = 160000;
    av_channel_layout_default(&a->ch_layout, 2);
    a->time_base = (AVRational){1, 48000};
    TRY(avcodec_open2(a, aac, NULL));
    if (a->frame_size != 1024)
      return AVERROR(EINVAL);
    TRY(stream_for(w, a, &w->astream));
    AVFrame *f = w->audio_frame = av_frame_alloc();
    if (!f)
      return AVERROR(ENOMEM);
    f->nb_samples = 1024;
    f->format = a->sample_fmt;
    f->sample_rate = a->sample_rate;
    TRY(av_channel_layout_copy(&f->ch_layout, &a->ch_layout));
    TRY(av_frame_get_buffer(f, 0));
  }
  av_dict_set(&opts, "hls_time", "1", 0);
  av_dict_set(&opts, "hls_list_size", "3", 0);
  av_dict_set(&opts, "hls_flags", "temp_file+independent_segments", 0);
  av_dict_set(&opts, "hls_segment_filename", "p%09d.ts", 0);
  TRY(avformat_write_header(w->out, &opts));
  av_dict_free(&opts);
  *output = w;
  return 0;
}

static int emit(Writer *w, AVCodecContext *encoder, AVStream *stream,
                AVFrame *frame) {
  TRY(avcodec_send_frame(encoder, frame));
  for (;;) {
    int result = avcodec_receive_packet(encoder, w->packet);
    if (result == AVERROR(EAGAIN) || result == AVERROR_EOF)
      return 0;
    TRY(result);
    w->packet->stream_index = stream->index;
    av_packet_rescale_ts(w->packet, encoder->time_base, stream->time_base);
    TRY(av_interleaved_write_frame(w->out, w->packet));
  }
}
API int media_video(Writer *w, AVFrame *sample, int64_t index) {
  AVFrame *f = av_frame_clone(sample);
  if (!f)
    return AVERROR(ENOMEM);
  f->pts = index;
  f->duration = 1;
  f->time_base = w->video->time_base;
  f->pict_type = index % w->video->gop_size == 0 ? AV_PICTURE_TYPE_I
                                                 : AV_PICTURE_TYPE_NONE;
  int result = emit(w, w->video, w->vstream, f);
  av_frame_free(&f);
  return result;
}
API int media_audio(Writer *w, const int16_t *pcm, int64_t index) {
  AVFrame *f = w->audio_frame;
  TRY(av_frame_make_writable(f));
  for (int c = 0; c < 2; ++c) {
    float *plane = (float *)f->data[c];
    for (int n = 0; n < 1024; ++n)
      plane[n] = pcm[n * 2 + c] / 32768.0f;
  }
  f->pts = index;
  return emit(w, w->audio, w->astream, f);
}
API int media_finish(Writer *w) {
  TRY(emit(w, w->video, w->vstream, NULL));
  if (w->audio)
    TRY(emit(w, w->audio, w->astream, NULL));
  TRY(av_write_trailer(w->out));
  avcodec_free_context(&w->video);
  avcodec_free_context(&w->audio);
  av_packet_free(&w->packet);
  av_frame_free(&w->audio_frame);
  avformat_free_context(w->out);
  av_free(w);
  return 0;
}
