/* Keep backend-specific FFmpeg options out of the packet and clock code.
 * Both profiles need closed, one-second GOPs for independently saved replays. */
static int open_video(AVCodecContext *v, const AVCodec *codec, int performance) {
  const char *name = codec->name;
  AVDictionary *opts = NULL;
  if (strstr(name, "_nvenc")) {
    av_dict_set(&opts, "preset", performance ? "p3" : "p5", 0);
    av_dict_set(&opts, "tune", performance ? "ll" : "hq", 0);
    av_dict_set(&opts, "zerolatency", "1", 0);
    av_dict_set(&opts, "forced-idr", "1", 0);
    if (!performance)
      av_dict_set(&opts, "spatial-aq", "1", 0);
  } else if (strstr(name, "_qsv")) {
    av_dict_set(&opts, "preset", performance ? "veryfast" : "medium", 0);
    av_dict_set(&opts, "async_depth", "2", 0);
    av_dict_set(&opts, "forced_idr", "1", 0);
  } else if (strstr(name, "_amf")) {
    av_dict_set(&opts, "quality", performance ? "speed" : "quality", 0);
    av_dict_set(&opts, "usage", "lowlatency", 0);
    av_dict_set(&opts, "forced_idr", "1", 0);
  } else if (!strcmp(name, "libaom-av1")) {
    av_dict_set(&opts, "usage", "realtime", 0);
    av_dict_set(&opts, "cpu-used", performance ? "8" : "7", 0);
    av_dict_set(&opts, "lag-in-frames", "0", 0);
    av_dict_set(&opts, "row-mt", "1", 0);
    v->thread_count = 8;
  } else {
    av_dict_set(&opts, "preset", performance ? "ultrafast" : "veryfast", 0);
    av_dict_set(&opts, "tune", "zerolatency", 0);
    v->thread_count = 4;
    if (codec->id == AV_CODEC_ID_HEVC)
      av_dict_set(&opts, "x265-params",
                  "pools=4:scenecut=0:open-gop=0:log-level=error", 0);
  }
  int result = avcodec_open2(v, codec, &opts);
  av_dict_free(&opts);
  return result;
}
