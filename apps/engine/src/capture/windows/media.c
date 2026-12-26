/* The public FFmpeg types stay on this side of the ABI. Rust owns timing and
 * worker lifetime. */
#define COBJMACROS
#include <d3d11_1.h>
#include <libavcodec/avcodec.h>
#include <libavfilter/avfilter.h>
#include <libavfilter/buffersink.h>
#include <libavformat/avformat.h>
#include <libavutil/hwcontext_d3d11va.h>
#include <libavutil/opt.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "encoding.h"

#pragma comment(lib, "dxguid.lib")

#define API __declspec(dllexport)
#define TRY(op)                                                                \
  do {                                                                         \
    int r_ = (op);                                                             \
    if (r_ < 0)                                                                \
      return r_;                                                               \
  } while (0)
#include "hdr.h"

typedef struct {
  AVFilterGraph *graph;
  AVFilterContext *sink;
} Source;
typedef struct {
  AVFormatContext *out;
  AVCodecContext *video, *audio[3];
  int tracks;
  AVStream *vstream, *astream[3];
  AVPacket *packet;
  AVFrame *audio_frame[3];
  int video_started;
  Hdr hdr;
  AVBufferRef *readback_pool;
  ID3D11VideoProcessorEnumerator *enumerator;
  ID3D11VideoProcessor *processor;
  ID3D11VideoContext1 *video_context;
} Writer;

API void media_error(int code, char *message, size_t size) {
  av_strerror(code, message, size);
}

API int media_source_v2(const char *description, int adapter, Source **out) {
  av_log_set_level(AV_LOG_WARNING);
  Source *src = av_mallocz(sizeof(*src));
  if (!src || !(src->graph = avfilter_graph_alloc()))
    return AVERROR(ENOMEM);
  // Source-only GPU graphs have no slices to parallelize. For host
  // conversion match the scaler's thread budget, independent of CPU count.
  src->graph->nb_threads = strchr(description, ',') ? 4 : 1;
  AVFilterInOut *inputs = NULL, *outputs = NULL;
  TRY(avfilter_graph_parse2(src->graph, description, &inputs, &outputs));
  if (inputs || !outputs || outputs->next)
    return AVERROR(EINVAL);
  TRY(avfilter_graph_create_filter(&src->sink,
                                   avfilter_get_by_name("buffersink"), "frames",
                                   NULL, NULL, src->graph));
  TRY(avfilter_link(outputs->filter_ctx, outputs->pad_idx, src->sink, 0));
  avfilter_inout_free(&outputs);
  if (adapter >= 0) {
    AVFilterContext *grab = src->graph->filters[0];
    if (strcmp(grab->filter->name, "ddagrab"))
      return AVERROR(EINVAL);
    char index[16];
    snprintf(index, sizeof(index), "%d", adapter);
    TRY(av_hwdevice_ctx_create(&grab->hw_device_ctx, AV_HWDEVICE_TYPE_D3D11VA,
                               index, NULL, 0));
  }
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

static void close_converter(Writer *w) {
  avfilter_graph_free(&w->hdr.graph);
  av_frame_free(&w->hdr.linear);
  av_buffer_unref(&w->readback_pool);
  if (w->processor)
    ID3D11VideoProcessor_Release(w->processor);
  if (w->enumerator)
    ID3D11VideoProcessorEnumerator_Release(w->enumerator);
  if (w->video_context)
    ID3D11VideoContext1_Release(w->video_context);
}

static int convert_nv12(Writer *w, const AVFrame *src, AVFrame *dst) {
  TRY(av_hwframe_get_buffer(
      w->readback_pool ? w->readback_pool : w->video->hw_frames_ctx, dst, 0));
  AVHWFramesContext *pool = (AVHWFramesContext *)dst->hw_frames_ctx->data;
  AVD3D11VADeviceContext *gpu = pool->device_ctx->hwctx;
  D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC in_desc = {
      .ViewDimension = D3D11_VPIV_DIMENSION_TEXTURE2D,
      .Texture2D.ArraySlice = (UINT)(uintptr_t)src->data[1]};
  D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC out_desc = {
      .ViewDimension = D3D11_VPOV_DIMENSION_TEXTURE2D};
  ID3D11VideoProcessorInputView *input = NULL;
  ID3D11VideoProcessorOutputView *output = NULL;
  HRESULT hr = ID3D11VideoDevice_CreateVideoProcessorInputView(
      gpu->video_device, (ID3D11Resource *)src->data[0], w->enumerator,
      &in_desc, &input);
  if (SUCCEEDED(hr))
    hr = ID3D11VideoDevice_CreateVideoProcessorOutputView(
        gpu->video_device, (ID3D11Resource *)dst->data[0], w->enumerator,
        &out_desc, &output);
  if (SUCCEEDED(hr)) {
    D3D11_VIDEO_PROCESSOR_STREAM stream = {.Enable = TRUE,
                                           .pInputSurface = input};
    gpu->lock(gpu->lock_ctx);
    hr = ID3D11VideoContext1_VideoProcessorBlt(w->video_context, w->processor,
                                               output, 0, 1, &stream);
    gpu->unlock(gpu->lock_ctx);
  }
  if (input)
    ID3D11VideoProcessorInputView_Release(input);
  if (output)
    ID3D11VideoProcessorOutputView_Release(output);
  if (FAILED(hr)) {
    av_log(NULL, AV_LOG_ERROR, "D3D11 NV12 conversion failed (0x%08lx)\n",
           (unsigned long)hr);
    return AVERROR_EXTERNAL;
  }
  dst->colorspace = AVCOL_SPC_BT709;
  dst->color_range = AVCOL_RANGE_MPEG;
  dst->color_trc = src->color_trc;
  dst->color_primaries = src->color_primaries;
  return 0;
}

static UINT capture_vendor(ID3D11Device *device) {
  IDXGIDevice *dxgi = NULL;
  IDXGIAdapter *adapter = NULL;
  DXGI_ADAPTER_DESC desc = {0};
  if (SUCCEEDED(ID3D11Device_QueryInterface(device, &IID_IDXGIDevice,
                                            (void **)&dxgi))) {
    if (SUCCEEDED(IDXGIDevice_GetAdapter(dxgi, &adapter))) {
      IDXGIAdapter_GetDesc(adapter, &desc);
      IDXGIAdapter_Release(adapter);
    }
    IDXGIDevice_Release(dxgi);
  }
  return desc.VendorId;
}

static int open_converter(Writer *w, const AVFrame *src, int fps,
                          UINT encoder_vendor) {
  AVHWFramesContext *capture = (AVHWFramesContext *)src->hw_frames_ctx->data;
  AVD3D11VADeviceContext *gpu = capture->device_ctx->hwctx;
  if (!gpu->video_device || !gpu->video_context)
    return AVERROR(ENOSYS);
  D3D11_VIDEO_PROCESSOR_CONTENT_DESC desc = {
      .InputFrameFormat = D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
      .InputFrameRate = {fps, 1},
      .OutputFrameRate = {fps, 1},
      .InputWidth = src->width,
      .OutputWidth = w->video->width,
      .InputHeight = src->height,
      .OutputHeight = w->video->height,
      .Usage = D3D11_VIDEO_USAGE_PLAYBACK_NORMAL};
  if (FAILED(ID3D11VideoContext_QueryInterface(gpu->video_context,
                                               &IID_ID3D11VideoContext1,
                                               (void **)&w->video_context)) ||
      FAILED(ID3D11VideoDevice_CreateVideoProcessorEnumerator(
          gpu->video_device, &desc, &w->enumerator)))
    return AVERROR(ENOSYS);
  const DXGI_COLOR_SPACE_TYPE rgb = DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709;
  const DXGI_COLOR_SPACE_TYPE yuv = DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709;
  ID3D11VideoProcessorEnumerator1 *formats = NULL;
  if (FAILED(ID3D11VideoProcessorEnumerator_QueryInterface(
          w->enumerator, &IID_ID3D11VideoProcessorEnumerator1,
          (void **)&formats)))
    return AVERROR(ENOSYS);
  BOOL supported = FALSE;
  HRESULT hr =
      ID3D11VideoProcessorEnumerator1_CheckVideoProcessorFormatConversion(
          formats, DXGI_FORMAT_B8G8R8A8_UNORM, rgb, DXGI_FORMAT_NV12, yuv,
          &supported);
  ID3D11VideoProcessorEnumerator1_Release(formats);
  if (FAILED(hr) || !supported ||
      FAILED(ID3D11VideoDevice_CreateVideoProcessor(
          gpu->video_device, w->enumerator, 0, &w->processor)))
    return AVERROR(ENOSYS);
  gpu->lock(gpu->lock_ctx);
  ID3D11VideoContext1_VideoProcessorSetStreamAutoProcessingMode(
      w->video_context, w->processor, 0, FALSE);
  ID3D11VideoContext1_VideoProcessorSetStreamFrameFormat(
      w->video_context, w->processor, 0, desc.InputFrameFormat);
  ID3D11VideoContext1_VideoProcessorSetStreamColorSpace1(w->video_context,
                                                         w->processor, 0, rgb);
  ID3D11VideoContext1_VideoProcessorSetOutputColorSpace1(w->video_context,
                                                         w->processor, yuv);
  if (desc.InputWidth != desc.OutputWidth || desc.InputHeight != desc.OutputHeight) {
    // Desktop Duplication supplies a full monitor texture, unlike pre-scaled WGC.
    int width = w->video->width, height = w->video->height;
    int x = FFMAX(0, (width - height * src->width / src->height) / 2);
    int y = FFMAX(0, (height - width * src->height / src->width) / 2);
    RECT fit = {x, y, width - x, height - y};
    ID3D11VideoContext1_VideoProcessorSetStreamDestRect(
        w->video_context, w->processor, 0, TRUE, &fit);
    D3D11_VIDEO_COLOR black = {0};
    ID3D11VideoContext1_VideoProcessorSetOutputBackgroundColor(
        w->video_context, w->processor, FALSE, &black);
  }
  gpu->unlock(gpu->lock_ctx);

  w->video->hw_frames_ctx = av_hwframe_ctx_alloc(capture->device_ref);
  if (!w->video->hw_frames_ctx)
    return AVERROR(ENOMEM);
  AVHWFramesContext *pool = (AVHWFramesContext *)w->video->hw_frames_ctx->data;
  pool->format = AV_PIX_FMT_D3D11;
  pool->sw_format = AV_PIX_FMT_NV12;
  pool->width = w->video->width;
  pool->height = w->video->height;
  ((AVD3D11VAFramesContext *)pool->hwctx)->BindFlags = D3D11_BIND_RENDER_TARGET;
  TRY(av_hwframe_ctx_init(w->video->hw_frames_ctx));
  AVFrame *test = av_frame_alloc();
  if (!test)
    return AVERROR(ENOMEM);
  int result = convert_nv12(w, src, test);
  av_frame_free(&test);
  if (result >= 0 && capture_vendor(gpu->device) != encoder_vendor) {
    // Send only selected NV12 frames across adapters; keep capture on the
    // presenting GPU.
    w->readback_pool = w->video->hw_frames_ctx;
    w->video->hw_frames_ctx = NULL;
    w->video->pix_fmt = AV_PIX_FMT_NV12;
  }
  return result;
}

typedef struct {
  int fps, video_kbps, tracks, audio_kbps, performance, hdr, width, height;
} WriterOptions;

API int media_writer_v3(AVFrame *sample, const char *name,
                        const WriterOptions *options, Writer **output) {
  const int fps = options->fps, hdr = options->hdr;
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
  v->width = options->width ? options->width : sample->width;
  v->height = options->height ? options->height : sample->height;
  v->pix_fmt = sample->format;
  if (hdr)
    TRY(open_hdr(&w->hdr, v, sample, !strncmp(name, "lib", 3)));
  // Give hardware encoders BT.709 NV12 for consistent Windows HD playback.
  if (sample->format == AV_PIX_FMT_D3D11) {
    int result = open_converter(w, sample, fps,
                                strstr(name, "_amf") ? 0x1002 : 0x10de);
    if (result < 0) {
      av_log(NULL, AV_LOG_WARNING, "D3D11 BT.709 conversion unavailable: %s\n",
             av_err2str(result));
      close_converter(w);
      avcodec_free_context(&w->video);
      av_packet_free(&w->packet);
      avformat_free_context(w->out);
      av_free(w);
      return result;
    }
  }
  v->bit_rate = v->rc_max_rate = v->rc_buffer_size = options->video_kbps * 1000;
  v->gop_size = fps;
  v->max_b_frames = 0;
  v->flags |= AV_CODEC_FLAG_CLOSED_GOP;
  v->color_trc = hdr ? AVCOL_TRC_SMPTE2084 : sample->color_trc;
  v->color_primaries = hdr ? AVCOL_PRI_BT2020 : AVCOL_PRI_BT709;
  v->colorspace = hdr ? AVCOL_SPC_BT2020_NCL : AVCOL_SPC_BT709;
  v->color_range = AVCOL_RANGE_MPEG;
  // Carry HEVC/AV1 decoder configuration in the fMP4 initialization segment.
  int fragmented = codec->id != AV_CODEC_ID_H264;
  if (fragmented)
    v->flags |= AV_CODEC_FLAG_GLOBAL_HEADER;
  TRY(open_video(v, codec, options->performance));
  AVDictionary *opts = NULL;
  TRY(stream_for(w, v, &w->vstream));
  if (codec->id == AV_CODEC_ID_HEVC)
    w->vstream->codecpar->codec_tag = MKTAG('h', 'v', 'c', '1');
  w->vstream->avg_frame_rate = v->framerate;
  if (options->tracks != 0 && options->tracks != 1 && options->tracks != 3)
    return AVERROR(EINVAL);
  w->tracks = options->tracks;
  for (int t = 0; t < w->tracks; ++t) {
    const AVCodec *aac = avcodec_find_encoder_by_name("aac");
    if (!aac)
      return AVERROR_ENCODER_NOT_FOUND;
    AVCodecContext *a = w->audio[t] = avcodec_alloc_context3(aac);
    if (!a)
      return AVERROR(ENOMEM);
    a->sample_rate = 48000;
    a->sample_fmt = AV_SAMPLE_FMT_FLTP;
    a->bit_rate = options->audio_kbps * 1000;
    if (fragmented)
      a->flags |= AV_CODEC_FLAG_GLOBAL_HEADER;
    av_channel_layout_default(&a->ch_layout, 2);
    a->time_base = (AVRational){1, 48000};
    TRY(avcodec_open2(a, aac, NULL));
    if (a->frame_size != 1024)
      return AVERROR(EINVAL);
    TRY(stream_for(w, a, &w->astream[t]));
    AVFrame *f = w->audio_frame[t] = av_frame_alloc();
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
  if (fragmented) {
    av_dict_set(&opts, "hls_segment_type", "fmp4", 0);
    av_dict_set(&opts, "hls_fmp4_init_filename", "init.mp4", 0);
  }
  av_dict_set(&opts, "hls_segment_filename",
              fragmented ? "p%09d.m4s" : "p%09d.ts", 0);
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
    if (stream == w->vstream)
      w->video_started = 1;
  }
}
API int media_video(Writer *w, AVFrame *sample, int64_t index) {
  AVFrame *f = w->processor || w->hdr.graph ? av_frame_alloc() : av_frame_clone(sample);
  if (!f)
    return AVERROR(ENOMEM);
  if (w->hdr.graph) {
    int result = convert_hdr(&w->hdr, sample, f, index);
    if (result < 0) {
      av_frame_free(&f);
      return result;
    }
  } else if (w->processor) {
    int result = convert_nv12(w, sample, f);
    if (result >= 0 && w->readback_pool) {
      AVFrame *host = av_frame_alloc();
      result = host ? av_hwframe_transfer_data(host, f, 0) : AVERROR(ENOMEM);
      if (result >= 0)
        result = av_frame_copy_props(host, f);
      av_frame_free(&f);
      f = host;
    }
    if (result < 0) {
      av_frame_free(&f);
      return result;
    }
  }
  f->pts = index;
  f->duration = 1;
  f->time_base = w->video->time_base;
  f->pict_type = index % w->video->gop_size == 0 ? AV_PICTURE_TYPE_I
                                                 : AV_PICTURE_TYPE_NONE;
  int result = emit(w, w->video, w->vstream, f);
  av_frame_free(&f);
  return result;
}
API int media_video_written(Writer *w, AVFrame *sample, int64_t index) {
  int result = media_video(w, sample, index);
  return result < 0 ? result : w->video_started;
}
API int media_audio_tracks(Writer *w, const int16_t *pcm, int64_t index) {
  for (int t = 0; t < w->tracks; ++t) {
    AVFrame *f = w->audio_frame[t];
    TRY(av_frame_make_writable(f));
    for (int c = 0; c < 2; ++c) {
      float *plane = (float *)f->data[c];
      for (int n = 0; n < 1024; ++n)
        plane[n] = pcm[(n * w->tracks + t) * 2 + c] / 32768.0f;
    }
    f->pts = index;
    TRY(emit(w, w->audio[t], w->astream[t], f));
  }
  return 0;
}
API int media_finish(Writer *w) {
  TRY(emit(w, w->video, w->vstream, NULL));
  for (int t = 0; t < w->tracks; ++t)
    TRY(emit(w, w->audio[t], w->astream[t], NULL));
  TRY(av_write_trailer(w->out));
  avcodec_free_context(&w->video);
  close_converter(w);
  for (int t = 0; t < w->tracks; ++t) {
    avcodec_free_context(&w->audio[t]);
    av_frame_free(&w->audio_frame[t]);
  }
  av_packet_free(&w->packet);
  avformat_free_context(w->out);
  av_free(w);
  return 0;
}
