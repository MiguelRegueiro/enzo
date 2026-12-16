#include "internal.h"

#include <libavcodec/avcodec.h>
#include <libavfilter/avfilter.h>
#include <libavfilter/buffersink.h>
#include <libavfilter/buffersrc.h>
#include <libavutil/avstring.h>
#include <libavutil/error.h>
#include <libavutil/hwcontext.h>
#include <libavutil/mem.h>
#include <libavutil/pixdesc.h>
#include <libswscale/swscale.h>
#include <limits.h>
#include <math.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#define ENZO_VIDEO_SEEK_TOLERANCE_SECONDS 0.050
#define ENZO_HLS_SEEK_MIN_PREROLL_SECONDS 1.0
#define ENZO_HLS_SEEK_MAX_RETRIES 8
#define ENZO_RECEIVE_RETRY_SEEK 4
#define ENZO_RECEIVE_SKIP 5

struct EnzoVideoDecoder {
    EnzoInput *input;
    AVCodecContext *codec;
    AVPacket *packet;
    AVFrame *frame;
    AVFrame *software_frame;
    AVFrame *filtered_frame;
    struct SwsContext *sws;
    AVFilterGraph *filter_graph;
    AVFilterContext *filter_source;
    AVFilterContext *filter_sink;
    enum AVPixelFormat hw_pix_fmt;
    int preference;
    int active_backend;
    double resume_pts;
    int replaying;
    int stream_index;
    AVRational time_base;
    int64_t timestamp_origin;
    int out_width;
    int out_height;
    size_t frame_bytes;
    int flushing;
    int64_t frame_index;
    double fallback_interval;
    int has_seek_target;
    int recover_hls_seek;
    int hls_seek_retries;
    double hls_seek_preroll;
    double seek_target;
    int filter_src_width;
    int filter_src_height;
    enum AVPixelFormat filter_src_format;
    int hw_filter_disabled;
};

static int seek_video_decoder_at(
    EnzoVideoDecoder *decoder,
    double seconds,
    const int *stop_flag,
    char *err,
    size_t err_len
);

static int retry_hls_video_seek(
    EnzoVideoDecoder *decoder,
    double decoded_pts,
    const int *stop_flag,
    char *err,
    size_t err_len
);

static int acceleration_preference(int requested) {
    const char *disabled = getenv("ENZO_DISABLE_HWACCEL");
    if (disabled != NULL && disabled[0] != '\0' && strcmp(disabled, "0") != 0) {
        return ENZO_SOFTWARE;
    }
    const char *enabled = getenv("ENZO_ENABLE_HWACCEL");
    if (enabled != NULL && enabled[0] != '\0' && strcmp(enabled, "0") != 0) {
        return ENZO_AUTO;
    }
    return requested;
}

int enzo_video_decoder_backend(const EnzoVideoDecoder *decoder) {
    return decoder->active_backend;
}

static int hw_filter_debug_enabled(void) {
    const char *value = getenv("ENZO_DEBUG_HW_FILTER");
    return value != NULL && value[0] != '\0' && strcmp(value, "0") != 0;
}

static void debug_hw_filter(const char *fmt, ...) {
    if (!hw_filter_debug_enabled()) {
        return;
    }

    fprintf(stderr, "enzo: vaapi filter: ");
    va_list args;
    va_start(args, fmt);
    vfprintf(stderr, fmt, args);
    va_end(args);
    fprintf(stderr, "\n");
}

static void debug_hw_filter_error(const char *stage, int ret) {
    if (!hw_filter_debug_enabled()) {
        return;
    }

    char detail[AV_ERROR_MAX_STRING_SIZE] = {0};
    av_strerror(ret, detail, sizeof(detail));
    debug_hw_filter("%s failed: %s (%d)", stage, detail, ret);
}

static int codec_hw_format(
    const AVCodec *codec, enum AVHWDeviceType type,
    enum AVPixelFormat *pix_fmt_out
) {
    for (int i = 0;; i++) {
        const AVCodecHWConfig *config = avcodec_get_hw_config(codec, i);
        if (config == NULL) {
            return 0;
        }
        if (
            (config->methods & AV_CODEC_HW_CONFIG_METHOD_HW_DEVICE_CTX) != 0 &&
            config->device_type == type
        ) {
            *pix_fmt_out = config->pix_fmt;
            return 1;
        }
    }
}

static enum AVPixelFormat video_get_format(
    AVCodecContext *codec,
    const enum AVPixelFormat *pix_fmts
) {
    EnzoVideoDecoder *decoder = codec->opaque;
    if (decoder != NULL && decoder->hw_pix_fmt != AV_PIX_FMT_NONE) {
        for (const enum AVPixelFormat *fmt = pix_fmts; *fmt != AV_PIX_FMT_NONE; fmt++) {
            if (*fmt == decoder->hw_pix_fmt) {
                return *fmt;
            }
        }
    }

    // FFmpeg calls get_format again without the failed format when the
    // device rejects a profile, pixel format or resolution.
    for (const enum AVPixelFormat *fmt = pix_fmts; *fmt != AV_PIX_FMT_NONE; fmt++) {
        const AVPixFmtDescriptor *desc = av_pix_fmt_desc_get(*fmt);
        if (desc && !(desc->flags & AV_PIX_FMT_FLAG_HWACCEL)) {
            return *fmt;
        }
    }
    return AV_PIX_FMT_NONE;
}

static const char *vaapi_device_path(void) {
    const char *configured = getenv("ENZO_VAAPI_DEVICE");
    if (configured != NULL && configured[0] != '\0') {
        return configured;
    }
    if (access("/dev/dri/renderD128", R_OK | W_OK) == 0) {
        return "/dev/dri/renderD128";
    }
    return NULL;
}

// Keep device support optional. Only attempt backends compiled into FFmpeg.
static const struct {
    int backend;
    enum AVHWDeviceType type;
} candidates[] = {
#if defined(__APPLE__)
    {ENZO_VIDEOTOOLBOX, AV_HWDEVICE_TYPE_VIDEOTOOLBOX},
#elif defined(__linux__) || defined(__FreeBSD__)
    {ENZO_VAAPI, AV_HWDEVICE_TYPE_VAAPI},
#ifdef __linux__
    {ENZO_NVDEC, AV_HWDEVICE_TYPE_CUDA},
#endif
#endif
    {ENZO_SOFTWARE, AV_HWDEVICE_TYPE_NONE}
};

int enzo_video_backend_supported(int backend) {
    for (size_t i = 0; candidates[i].type != AV_HWDEVICE_TYPE_NONE; i++) {
        if (backend == candidates[i].backend) {
            enum AVHWDeviceType type = AV_HWDEVICE_TYPE_NONE;
            while ((type = av_hwdevice_iterate_types(type)) != AV_HWDEVICE_TYPE_NONE) {
                if (type == candidates[i].type) {
                    return 1;
                }
            }
            return 0;
        }
    }
    return 0;
}

static void enable_hardware(EnzoVideoDecoder *decoder, const AVCodec *codec) {
    for (size_t i = 0; candidates[i].type != AV_HWDEVICE_TYPE_NONE; i++) {
        if (decoder->preference != ENZO_AUTO && decoder->preference != candidates[i].backend) {
            continue;
        }
        enum AVPixelFormat fmt = AV_PIX_FMT_NONE;
        enum AVHWDeviceType type = candidates[i].type;
        if (!codec_hw_format(codec, type, &fmt)) {
            continue;
        }
        const char *device = type == AV_HWDEVICE_TYPE_VAAPI ? vaapi_device_path() : NULL;
        AVBufferRef *ctx = NULL;
        if (av_hwdevice_ctx_create(&ctx, type, device, NULL, 0) < 0) {
            continue;
        }
        decoder->codec->hw_device_ctx = ctx;
        decoder->hw_pix_fmt = fmt;
        decoder->codec->opaque = decoder;
        decoder->codec->get_format = video_get_format;
        return;
    }
}

static int configure_video_codec(
    EnzoVideoDecoder *decoder,
    AVStream *stream,
    const AVCodec *codec,
    int allow_hwaccel,
    char *err,
    size_t err_len
) {
    decoder->hw_pix_fmt = AV_PIX_FMT_NONE;
    decoder->codec = avcodec_alloc_context3(codec);
    if (decoder->codec == NULL) {
        enzo_set_error(err, err_len, "failed to allocate video codec context");
        return -1;
    }

    int ret = avcodec_parameters_to_context(decoder->codec, stream->codecpar);
    if (ret < 0) {
        enzo_set_ffmpeg_error(err, err_len, "failed to copy video codec parameters", ret);
        avcodec_free_context(&decoder->codec);
        return -1;
    }

    decoder->codec->thread_count = 0;
    if (allow_hwaccel && decoder->preference != ENZO_SOFTWARE) {
        enable_hardware(decoder, codec);
    }

    return 0;
}

static int open_video_codec(
    EnzoVideoDecoder *decoder,
    AVStream *stream,
    const AVCodec *codec,
    char *err,
    size_t err_len
) {
    if (configure_video_codec(decoder, stream, codec, 1, err, err_len) < 0) {
        return -1;
    }

    int ret = avcodec_open2(decoder->codec, codec, NULL);
    if (ret >= 0) {
        return 0;
    }

    if (decoder->hw_pix_fmt == AV_PIX_FMT_NONE) {
        enzo_set_ffmpeg_error(err, err_len, "failed to open video decoder", ret);
        return -1;
    }

    avcodec_free_context(&decoder->codec);
    if (configure_video_codec(decoder, stream, codec, 0, err, err_len) < 0) {
        return -1;
    }

    ret = avcodec_open2(decoder->codec, codec, NULL);
    if (ret < 0) {
        enzo_set_ffmpeg_error(err, err_len, "failed to open video decoder", ret);
        return -1;
    }

    return 0;
}

static void close_hw_filter(EnzoVideoDecoder *decoder) {
    if (decoder == NULL) {
        return;
    }
    avfilter_graph_free(&decoder->filter_graph);
    decoder->filter_source = NULL;
    decoder->filter_sink = NULL;
    decoder->filter_src_width = 0;
    decoder->filter_src_height = 0;
    decoder->filter_src_format = AV_PIX_FMT_NONE;
}

int enzo_video_decoder_resize(EnzoVideoDecoder *decoder, int width, int height) {
    if (!decoder || width <= 0 || height <= 0 || width > INT_MAX / 3 ||
        (size_t)height > SIZE_MAX / 3 / (size_t)width) {
        return -1;
    }
    close_hw_filter(decoder);
    decoder->out_width = width;
    decoder->out_height = height;
    decoder->frame_bytes = (size_t)width * height * 3;
    return 0;
}

int enzo_video_decoder_open(
    const char *path,
    int out_width,
    int out_height,
    double fps,
    int acceleration,
    EnzoVideoDecoder **out,
    char *err,
    size_t err_len
) {
    enzo_suppress_ffmpeg_logs();

    if (
        path == NULL ||
        out == NULL ||
        out_width <= 0 ||
        out_height <= 0 ||
        out_width > INT_MAX / 3
    ) {
        enzo_set_error(err, err_len, "invalid video decoder arguments");
        return -1;
    }
    size_t width = (size_t)out_width;
    size_t height = (size_t)out_height;
    if (height > SIZE_MAX / width) {
        enzo_set_error(err, err_len, "video frame dimensions are too large");
        return -1;
    }
    size_t pixels = width * height;
    if (pixels > SIZE_MAX / 3) {
        enzo_set_error(err, err_len, "video frame buffer is too large");
        return -1;
    }

    EnzoVideoDecoder *decoder = calloc(1, sizeof(EnzoVideoDecoder));
    if (decoder == NULL) {
        enzo_set_error(err, err_len, "failed to allocate video decoder");
        return -1;
    }
    decoder->hw_pix_fmt = AV_PIX_FMT_NONE;
    decoder->out_width = out_width;
    decoder->out_height = out_height;
    decoder->frame_bytes = pixels * 3;
    decoder->fallback_interval =
        1.0 / (isfinite(fps) && fps > 0.0 ? fps : 30.0);

    int ret = enzo_input_open(path, NULL, &decoder->input);
    if (ret < 0) {
        enzo_set_ffmpeg_error(err, err_len, "failed to open input", ret);
        enzo_video_decoder_close(decoder);
        return -1;
    }
    AVFormatContext *format = enzo_input_format(decoder->input);

    ret = enzo_input_find_stream_info(decoder->input, NULL);
    if (ret < 0) {
        enzo_set_ffmpeg_error(err, err_len, "failed to read stream info", ret);
        enzo_video_decoder_close(decoder);
        return -1;
    }

    decoder->stream_index =
        av_find_best_stream(format, AVMEDIA_TYPE_VIDEO, -1, -1, NULL, 0);
    if (decoder->stream_index < 0) {
        enzo_set_error(err, err_len, "input has no video stream");
        enzo_video_decoder_close(decoder);
        return -1;
    }

    AVStream *stream = format->streams[decoder->stream_index];
    decoder->time_base = stream->time_base;
    decoder->timestamp_origin =
        enzo_stream_timestamp_origin(format, stream);
    const AVCodec *codec = avcodec_find_decoder(stream->codecpar->codec_id);
    if (codec == NULL) {
        enzo_set_error(err, err_len, "failed to find video decoder");
        enzo_video_decoder_close(decoder);
        return -1;
    }

    // A hardware failure can require replaying packets from a keyframe.
    // Avoid a destructive restart on live inputs that cannot seek back.
    decoder->preference = acceleration_preference(acceleration);
    if (format->duration <= 0 || (format->ctx_flags & AVFMTCTX_UNSEEKABLE) ||
        (format->pb && !(format->pb->seekable & AVIO_SEEKABLE_NORMAL))) {
        decoder->preference = ENZO_SOFTWARE;
    }
    if (open_video_codec(decoder, stream, codec, err, err_len) < 0) {
        enzo_video_decoder_close(decoder);
        return -1;
    }

    decoder->packet = av_packet_alloc();
    decoder->frame = av_frame_alloc();
    decoder->software_frame = av_frame_alloc();
    decoder->filtered_frame = av_frame_alloc();
    if (
        decoder->packet == NULL ||
        decoder->frame == NULL ||
        decoder->software_frame == NULL ||
        decoder->filtered_frame == NULL
    ) {
        enzo_set_error(err, err_len, "failed to allocate video packet/frame");
        enzo_video_decoder_close(decoder);
        return -1;
    }

    *out = decoder;
    return 0;
}

static AVRational valid_sample_aspect_ratio(const AVFrame *frame) {
    AVRational ratio = frame->sample_aspect_ratio;
    if (ratio.num <= 0 || ratio.den <= 0) {
        ratio = (AVRational){1, 1};
    }
    return ratio;
}

static int configure_vaapi_filter(
    EnzoVideoDecoder *decoder,
    const AVFrame *frame,
    enum AVPixelFormat output_format
) {
    if (frame->hw_frames_ctx == NULL) {
        debug_hw_filter("source frame has no hw_frames_ctx");
        return -1;
    }
    const char *output_format_name = av_get_pix_fmt_name(output_format);
    if (output_format_name == NULL) {
        debug_hw_filter("unknown output pixel format %d", output_format);
        return -1;
    }

    close_hw_filter(decoder);

    AVFilterGraph *graph = avfilter_graph_alloc();
    if (graph == NULL) {
        debug_hw_filter("failed to allocate filter graph");
        return -1;
    }

    const AVFilter *buffer_filter = avfilter_get_by_name("buffer");
    const AVFilter *scale_filter = avfilter_get_by_name("scale_vaapi");
    const AVFilter *download_filter = avfilter_get_by_name("hwdownload");
    const AVFilter *format_filter = avfilter_get_by_name("format");
    const AVFilter *sink_filter = avfilter_get_by_name("buffersink");
    if (
        buffer_filter == NULL ||
        scale_filter == NULL ||
        download_filter == NULL ||
        format_filter == NULL ||
        sink_filter == NULL
    ) {
        debug_hw_filter("required filter is unavailable");
        avfilter_graph_free(&graph);
        return -1;
    }

    AVFilterContext *source = NULL;
    AVFilterContext *scale = NULL;
    AVFilterContext *download = NULL;
    AVFilterContext *format = NULL;
    AVFilterContext *sink = NULL;
    int ret = 0;
    source = avfilter_graph_alloc_filter(graph, buffer_filter, "video_in");
    if (source == NULL) {
        debug_hw_filter("failed to allocate buffer source");
        avfilter_graph_free(&graph);
        return -1;
    }

    AVBufferSrcParameters *params = av_buffersrc_parameters_alloc();
    if (params == NULL) {
        debug_hw_filter("failed to allocate buffer source parameters");
        avfilter_graph_free(&graph);
        return -1;
    }
    AVRational aspect = valid_sample_aspect_ratio(frame);
    params->format = frame->format;
    params->width = frame->width;
    params->height = frame->height;
    params->time_base = decoder->time_base;
    params->sample_aspect_ratio = aspect;
    params->hw_frames_ctx = av_buffer_ref(frame->hw_frames_ctx);
    if (params->hw_frames_ctx == NULL) {
        debug_hw_filter("failed to reference hw_frames_ctx");
        av_free(params);
        avfilter_graph_free(&graph);
        return -1;
    }
    ret = av_buffersrc_parameters_set(source, params);
    av_buffer_unref(&params->hw_frames_ctx);
    av_free(params);
    if (ret < 0) {
        debug_hw_filter_error("set buffer source parameters", ret);
        avfilter_graph_free(&graph);
        return -1;
    }
    ret = avfilter_init_str(source, NULL);
    if (ret < 0) {
        debug_hw_filter_error("initialize buffer source", ret);
        avfilter_graph_free(&graph);
        return -1;
    }

    char scale_args[128];
    int written = snprintf(
        scale_args,
        sizeof(scale_args),
        "w=%d:h=%d:format=%s",
        decoder->out_width,
        decoder->out_height,
        output_format_name
    );
    if (written < 0 || (size_t)written >= sizeof(scale_args)) {
        debug_hw_filter("scale args are too long");
        avfilter_graph_free(&graph);
        return -1;
    }

    ret = avfilter_graph_create_filter(
        &scale,
        scale_filter,
        "vaapi_scale",
        scale_args,
        NULL,
        graph
    );
    if (ret < 0) {
        debug_hw_filter_error("create scale_vaapi", ret);
        avfilter_graph_free(&graph);
        return -1;
    }
    ret = avfilter_graph_create_filter(
        &download,
        download_filter,
        "vaapi_download",
        NULL,
        NULL,
        graph
    );
    if (ret < 0) {
        debug_hw_filter_error("create hwdownload", ret);
        avfilter_graph_free(&graph);
        return -1;
    }

    char format_args[64];
    written = snprintf(
        format_args,
        sizeof(format_args),
        "pix_fmts=%s",
        output_format_name
    );
    if (written < 0 || (size_t)written >= sizeof(format_args)) {
        debug_hw_filter("format args are too long");
        avfilter_graph_free(&graph);
        return -1;
    }
    ret = avfilter_graph_create_filter(
        &format,
        format_filter,
        "download_format",
        format_args,
        NULL,
        graph
    );
    if (ret < 0) {
        debug_hw_filter_error("create download format", ret);
        avfilter_graph_free(&graph);
        return -1;
    }
    ret = avfilter_graph_create_filter(
        &sink,
        sink_filter,
        "video_out",
        NULL,
        NULL,
        graph
    );
    if (ret < 0) {
        debug_hw_filter_error("create buffer sink", ret);
        avfilter_graph_free(&graph);
        return -1;
    }

    ret = avfilter_link(source, 0, scale, 0);
    if (ret < 0) {
        debug_hw_filter_error("link source to scale_vaapi", ret);
    }
    if (ret >= 0) {
        ret = avfilter_link(scale, 0, download, 0);
        if (ret < 0) {
            debug_hw_filter_error("link scale_vaapi to hwdownload", ret);
        }
    }
    if (ret >= 0) {
        ret = avfilter_link(download, 0, format, 0);
        if (ret < 0) {
            debug_hw_filter_error("link hwdownload to format", ret);
        }
    }
    if (ret >= 0) {
        ret = avfilter_link(format, 0, sink, 0);
        if (ret < 0) {
            debug_hw_filter_error("link format to sink", ret);
        }
    }
    if (ret >= 0) {
        ret = avfilter_graph_config(graph, NULL);
        if (ret < 0) {
            debug_hw_filter_error("configure graph", ret);
        }
    }
    if (ret < 0) {
        avfilter_graph_free(&graph);
        return -1;
    }

    decoder->filter_graph = graph;
    decoder->filter_source = source;
    decoder->filter_sink = sink;
    decoder->filter_src_width = frame->width;
    decoder->filter_src_height = frame->height;
    decoder->filter_src_format = (enum AVPixelFormat)frame->format;
    debug_hw_filter(
        "configured %dx%d -> %dx%d %s",
        frame->width,
        frame->height,
        decoder->out_width,
        decoder->out_height,
        output_format_name
    );
    return 0;
}

static int configure_best_vaapi_filter(
    EnzoVideoDecoder *decoder,
    const AVFrame *frame
) {
    if (configure_vaapi_filter(decoder, frame, AV_PIX_FMT_RGB0) == 0) {
        return 0;
    }
    // Avoid downconverting high-bit-depth input to an 8-bit YUV
    // intermediate when the device cannot output RGB directly.
    const AVPixFmtDescriptor *desc = av_pix_fmt_desc_get(decoder->codec->sw_pix_fmt);
    if (!desc || desc->comp[0].depth > 8) {
        return -1;
    }
    return configure_vaapi_filter(decoder, frame, AV_PIX_FMT_NV12);
}

static const AVFrame *filter_vaapi_frame(EnzoVideoDecoder *decoder) {
    if (decoder->hw_filter_disabled || decoder->hw_pix_fmt != AV_PIX_FMT_VAAPI) {
        return NULL;
    }
    if (decoder->hw_pix_fmt == AV_PIX_FMT_NONE) {
        return NULL;
    }
    if (decoder->frame->format != decoder->hw_pix_fmt) {
        debug_hw_filter(
            "skipping non-hardware frame format %d, expected %d",
            decoder->frame->format,
            decoder->hw_pix_fmt
        );
        return NULL;
    }

    if (
        decoder->filter_graph == NULL ||
        decoder->filter_src_width != decoder->frame->width ||
        decoder->filter_src_height != decoder->frame->height ||
        decoder->filter_src_format != (enum AVPixelFormat)decoder->frame->format
    ) {
        if (configure_best_vaapi_filter(decoder, decoder->frame) < 0) {
            decoder->hw_filter_disabled = 1;
            close_hw_filter(decoder);
            return NULL;
        }
    }

    av_frame_unref(decoder->filtered_frame);
    int ret = av_buffersrc_add_frame_flags(
        decoder->filter_source,
        decoder->frame,
        AV_BUFFERSRC_FLAG_KEEP_REF
    );
    if (ret < 0) {
        debug_hw_filter_error("add frame to graph", ret);
        decoder->hw_filter_disabled = 1;
        close_hw_filter(decoder);
        return NULL;
    }

    ret = av_buffersink_get_frame(decoder->filter_sink, decoder->filtered_frame);
    if (ret < 0) {
        debug_hw_filter_error("get filtered frame", ret);
        decoder->hw_filter_disabled = 1;
        close_hw_filter(decoder);
        av_frame_unref(decoder->filtered_frame);
        return NULL;
    }

    return decoder->filtered_frame;
}

static const AVFrame *download_video_frame(
    EnzoVideoDecoder *decoder,
    char *err,
    size_t err_len
) {
    if (
        decoder->hw_pix_fmt == AV_PIX_FMT_NONE ||
        decoder->frame->format != decoder->hw_pix_fmt
    ) {
        return decoder->frame;
    }

    av_frame_unref(decoder->software_frame);
    int ret = av_hwframe_transfer_data(
        decoder->software_frame,
        decoder->frame,
        0
    );
    if (ret < 0) {
        enzo_set_ffmpeg_error(err, err_len, "failed to download hardware video frame", ret);
        return NULL;
    }

    // Hardware transfers copy pixels but can leave the color metadata unset.
    decoder->software_frame->colorspace = decoder->frame->colorspace;
    decoder->software_frame->color_range = decoder->frame->color_range;
    return decoder->software_frame;
}

static int copy_rgb0_video_frame(
    EnzoVideoDecoder *decoder,
    const AVFrame *frame,
    uint8_t *rgb_out,
    char *err,
    size_t err_len
) {
    if (
        frame->format != AV_PIX_FMT_RGB0 ||
        frame->width != decoder->out_width ||
        frame->height != decoder->out_height
    ) {
        return 0;
    }
    size_t min_src_stride = (size_t)decoder->out_width * 4;
    if (
        frame->data[0] == NULL ||
        frame->linesize[0] < 0 ||
        (size_t)frame->linesize[0] < min_src_stride
    ) {
        enzo_set_error(err, err_len, "decoded RGB0 video frame has invalid layout");
        return -1;
    }

    const size_t src_stride = (size_t)frame->linesize[0];
    const size_t dst_stride = (size_t)decoder->out_width * 3;
    for (int y = 0; y < decoder->out_height; y++) {
        const uint8_t *src = frame->data[0] + (size_t)y * src_stride;
        uint8_t *dst = rgb_out + (size_t)y * dst_stride;
        for (int x = 0; x < decoder->out_width; x++) {
            dst[0] = src[0];
            dst[1] = src[1];
            dst[2] = src[2];
            src += 4;
            dst += 3;
        }
    }

    return 1;
}

static int configure_yuv_colors(struct SwsContext *sws, const AVFrame *frame) {
    const AVPixFmtDescriptor *desc = av_pix_fmt_desc_get(frame->format);
    if (!desc || desc->nb_components < 3 || (desc->flags & AV_PIX_FMT_FLAG_RGB)) {
        return 0;
    }

    int matrix = SWS_CS_DEFAULT;
    switch (frame->colorspace) {
        case AVCOL_SPC_BT709: matrix = SWS_CS_ITU709; break;
        case AVCOL_SPC_FCC: matrix = SWS_CS_FCC; break;
        case AVCOL_SPC_SMPTE240M: matrix = SWS_CS_SMPTE240M; break;
        case AVCOL_SPC_BT2020_NCL: matrix = SWS_CS_BT2020; break;
        default: break;
    }
    const int full = frame->color_range == AVCOL_RANGE_JPEG ||
        (frame->color_range == AVCOL_RANGE_UNSPECIFIED && av_strstart(desc->name, "yuvj", NULL));
    const int *coefficients = sws_getCoefficients(matrix);
    int *src, *dst, src_range, dst_range, brightness, contrast, saturation;
    // Keep the cached converter intact unless the input metadata changed.
    if (sws_getColorspaceDetails(sws, &src, &src_range, &dst, &dst_range,
                                 &brightness, &contrast, &saturation) >= 0 &&
        src_range == full && memcmp(src, coefficients, 4 * sizeof(int)) == 0) {
        return 0;
    }
    return sws_setColorspaceDetails(sws, coefficients, full, coefficients, 1,
                                    0, 1 << 16, 1 << 16);
}

static int scale_video_frame(
    EnzoVideoDecoder *decoder,
    const AVFrame *frame,
    uint8_t *rgb_out,
    char *err,
    size_t err_len
) {
    if (
        frame == NULL ||
        frame->width <= 0 ||
        frame->height <= 0 ||
        frame->format == AV_PIX_FMT_NONE
    ) {
        enzo_set_error(err, err_len, "decoded video frame has invalid dimensions or format");
        return -1;
    }

    int copied = copy_rgb0_video_frame(decoder, frame, rgb_out, err, err_len);
    if (copied != 0) {
        return copied < 0 ? -1 : 0;
    }

    decoder->sws = sws_getCachedContext(
        decoder->sws,
        frame->width,
        frame->height,
        (enum AVPixelFormat)frame->format,
        decoder->out_width,
        decoder->out_height,
        AV_PIX_FMT_RGB24,
        SWS_BILINEAR,
        NULL,
        NULL,
        NULL
    );
    if (decoder->sws == NULL) {
        enzo_set_error(err, err_len, "failed to allocate video scaler");
        return -1;
    }

    if (configure_yuv_colors(decoder->sws, frame) < 0) {
        enzo_set_error(err, err_len, "failed to configure video color conversion");
        return -1;
    }

    uint8_t *dst_data[4] = {rgb_out, NULL, NULL, NULL};
    int dst_linesize[4] = {decoder->out_width * 3, 0, 0, 0};
    int scaled_rows = sws_scale(
        decoder->sws,
        (const uint8_t *const *)frame->data,
        frame->linesize,
        0,
        frame->height,
        dst_data,
        dst_linesize
    );
    if (scaled_rows <= 0) {
        enzo_set_error(err, err_len, "failed to scale video frame");
        return -1;
    }

    return 0;
}

static int receive_video_frame(
    EnzoVideoDecoder *decoder,
    uint8_t *rgb_out,
    double *pts_out,
    double drop_before_pts,
    char *err,
    size_t err_len
) {
    int ret = avcodec_receive_frame(decoder->codec, decoder->frame);
    if (ret == 0) {
        int64_t timestamp = decoder->frame->best_effort_timestamp;
        if (timestamp != AV_NOPTS_VALUE) {
            *pts_out =
                (double)(timestamp - decoder->timestamp_origin) *
                av_q2d(decoder->time_base);
        } else {
            *pts_out = (double)decoder->frame_index * decoder->fallback_interval;
        }
        decoder->frame_index++;

        if (decoder->recover_hls_seek) {
            double recovery_tolerance = fmax(
                ENZO_VIDEO_SEEK_TOLERANCE_SECONDS,
                decoder->fallback_interval
            );
            if (*pts_out > decoder->seek_target + recovery_tolerance &&
                decoder->hls_seek_retries < ENZO_HLS_SEEK_MAX_RETRIES &&
                decoder->hls_seek_preroll < decoder->seek_target) {
                av_frame_unref(decoder->frame);
                return ENZO_RECEIVE_RETRY_SEEK;
            }
            decoder->recover_hls_seek = 0;
        }

        // A recovery seek may land on an earlier keyframe. The ordinary
        // seek tolerance must not replay a frame already shown.
        if (decoder->replaying && timestamp != AV_NOPTS_VALUE && *pts_out <= decoder->resume_pts) {
            av_frame_unref(decoder->frame);
            return ENZO_RECEIVE_SKIP;
        }
        decoder->replaying = 0;
        if (decoder->has_seek_target &&
            *pts_out + ENZO_VIDEO_SEEK_TOLERANCE_SECONDS < decoder->seek_target) {
            av_frame_unref(decoder->frame);
            return ENZO_RECEIVE_SKIP;
        }
        decoder->has_seek_target = 0;

        if (isfinite(drop_before_pts) && *pts_out < drop_before_pts) {
            av_frame_unref(decoder->frame);
            return 3;
        }

        const int format = decoder->frame->format;
        const AVFrame *scale_frame = filter_vaapi_frame(decoder);
        if (scale_frame == NULL) {
            scale_frame = download_video_frame(decoder, err, err_len);
        }
        if (scale_frame == NULL) {
            av_frame_unref(decoder->frame);
            return -1;
        }
        if (scale_video_frame(decoder, scale_frame, rgb_out, err, err_len) < 0) {
            av_frame_unref(decoder->frame);
            av_frame_unref(decoder->software_frame);
            return -1;
        }

        av_frame_unref(decoder->frame);
        av_frame_unref(decoder->software_frame);
        av_frame_unref(decoder->filtered_frame);
        switch (format) {
            case AV_PIX_FMT_VAAPI: decoder->active_backend = ENZO_VAAPI; break;
            case AV_PIX_FMT_VIDEOTOOLBOX: decoder->active_backend = ENZO_VIDEOTOOLBOX; break;
            case AV_PIX_FMT_CUDA: decoder->active_backend = ENZO_NVDEC; break;
            default: decoder->active_backend = ENZO_SOFTWARE; break;
        }
        decoder->resume_pts = *pts_out;
        return 1;
    }

    if (ret == AVERROR(EAGAIN)) {
        return 2;
    }
    if (ret == AVERROR_EOF) {
        return 0;
    }

    enzo_set_ffmpeg_error(err, err_len, "failed to receive video frame", ret);
    return -1;
}

// One retry only. Keep the demuxer, playback clock and seek generation.
static int retry_in_software(
    EnzoVideoDecoder *decoder, const int *stop_flag, char *err, size_t err_len
) {
    if (decoder->hw_pix_fmt == AV_PIX_FMT_NONE || enzo_stop_requested(stop_flag)) {
        return -1;
    }
    AVStream *stream = enzo_input_format(decoder->input)->streams[decoder->stream_index];
    const AVCodec *codec = decoder->codec->codec;
    av_frame_unref(decoder->frame);
    av_frame_unref(decoder->software_frame);
    av_frame_unref(decoder->filtered_frame);
    close_hw_filter(decoder);
    avcodec_free_context(&decoder->codec);
    if (configure_video_codec(decoder, stream, codec, 0, err, err_len) < 0 ||
        avcodec_open2(decoder->codec, codec, NULL) < 0) {
        enzo_set_error(err, err_len, "could not reopen software decoder");
        return -1;
    }
    int had_frame = decoder->active_backend != ENZO_AUTO;
    int ret = enzo_video_decoder_seek(decoder, decoder->resume_pts, 1, stop_flag, err, err_len);
    decoder->replaying = had_frame;
    return ret;
}

int enzo_video_decoder_next(
    EnzoVideoDecoder *decoder,
    uint8_t *rgb_out,
    size_t rgb_len,
    double *pts_out,
    double drop_before_pts,
    const int *stop_flag,
    const int *seek_generation,
    int expected_seek_generation,
    char *err,
    size_t err_len
) {
    if (decoder == NULL || rgb_out == NULL || pts_out == NULL) {
        enzo_set_error(err, err_len, "invalid video frame arguments");
        return -1;
    }
    if (rgb_len < decoder->frame_bytes) {
        enzo_set_error(
            err,
            err_len,
            "video frame buffer is too small: need %zu bytes, received %zu",
            decoder->frame_bytes,
            rgb_len
        );
        return -1;
    }

    while (!enzo_stop_requested(stop_flag)) {
        if (enzo_seek_generation_value(seek_generation) != expected_seek_generation) {
            return 2;
        }
        int status =
            receive_video_frame(decoder, rgb_out, pts_out, drop_before_pts, err, err_len);
        // A discarded frame may be followed by more buffered frames,
        // even after EOF. Only EAGAIN means the decoder needs input.
        if (status == ENZO_RECEIVE_SKIP) {
            continue;
        }
        if (status == ENZO_RECEIVE_RETRY_SEEK) {
            if (enzo_seek_generation_value(seek_generation) != expected_seek_generation) {
                return 2;
            }
            int retry_status = retry_hls_video_seek(
                decoder,
                *pts_out,
                stop_flag,
                err,
                err_len
            );
            if (retry_status < 0) {
                return -1;
            }
            if (retry_status > 0) {
                return 0;
            }
            continue;
        }
        if (status < 0 && retry_in_software(decoder, stop_flag, err, err_len) == 0) {
            continue;
        }
        if (status == 1 || status == 0 || status == -1 || status == 3) {
            return status;
        }
        if (enzo_seek_generation_value(seek_generation) != expected_seek_generation) {
            return 2;
        }

        if (decoder->flushing) {
            return 0;
        }

        int ret = enzo_input_read_frame(
            decoder->input,
            decoder->packet,
            stop_flag
        );
        if (ret == AVERROR_EOF) {
            decoder->flushing = 1;
            ret = avcodec_send_packet(decoder->codec, NULL);
            if (ret < 0 && ret != AVERROR_EOF) {
                if (retry_in_software(decoder, stop_flag, err, err_len) == 0) {
                    continue;
                }
                enzo_set_ffmpeg_error(err, err_len, "failed to flush video decoder", ret);
                return -1;
            }
            continue;
        }
        if (ret == AVERROR_EXIT && enzo_stop_requested(stop_flag)) {
            return 0;
        }
        if (ret < 0) {
            enzo_set_ffmpeg_error(err, err_len, "failed to read video packet", ret);
            return -1;
        }

        if (decoder->packet->stream_index == decoder->stream_index) {
            ret = avcodec_send_packet(decoder->codec, decoder->packet);
            av_packet_unref(decoder->packet);
            if (ret < 0 && ret != AVERROR(EAGAIN)) {
                if (retry_in_software(decoder, stop_flag, err, err_len) == 0) {
                    continue;
                }
                enzo_set_ffmpeg_error(err, err_len, "failed to send video packet", ret);
                return -1;
            }
        } else {
            av_packet_unref(decoder->packet);
        }
    }

    return 0;
}

static int seek_video_decoder_at(
    EnzoVideoDecoder *decoder,
    double seconds,
    const int *stop_flag,
    char *err,
    size_t err_len
) {
    AVFormatContext *format = enzo_input_format(decoder->input);
    AVStream *stream = format->streams[decoder->stream_index];
    int64_t timestamp = av_rescale_q(
        (int64_t)(seconds * (double)AV_TIME_BASE),
        AV_TIME_BASE_Q,
        stream->time_base
    ) + decoder->timestamp_origin;
    int ret = enzo_input_seek_frame(
        decoder->input,
        decoder->stream_index,
        timestamp,
        AVSEEK_FLAG_BACKWARD,
        stop_flag
    );
    if (ret == AVERROR_EXIT && enzo_stop_requested(stop_flag)) {
        return 1;
    }
    if (ret < 0) {
        enzo_set_ffmpeg_error(err, err_len, "failed to seek video", ret);
        return -1;
    }

    avcodec_flush_buffers(decoder->codec);
    close_hw_filter(decoder);
    decoder->flushing = 0;
    decoder->frame_index = (int64_t)(seconds / decoder->fallback_interval);
    return 0;
}

static int retry_hls_video_seek(
    EnzoVideoDecoder *decoder,
    double decoded_pts,
    const int *stop_flag,
    char *err,
    size_t err_len
) {
    double overshoot = decoded_pts - decoder->seek_target;
    /*
     * Segment duration is not exposed by the public demuxer API. Grow the
     * preroll until the requested segment's keyframe survives demuxing.
     */
    double preroll = decoder->hls_seek_preroll > 0.0
        ? decoder->hls_seek_preroll * 2.0
        : fmax(ENZO_HLS_SEEK_MIN_PREROLL_SECONDS, overshoot * 2.0);
    decoder->hls_seek_preroll = fmin(preroll, decoder->seek_target);
    decoder->hls_seek_retries++;

    int ret = seek_video_decoder_at(
        decoder,
        decoder->seek_target - decoder->hls_seek_preroll,
        stop_flag,
        err,
        err_len
    );
    if (ret == 0) {
        decoder->recover_hls_seek = 1;
    }
    return ret;
}

int enzo_video_decoder_seek(
    EnzoVideoDecoder *decoder,
    double seconds,
    int exact,
    const int *stop_flag,
    char *err,
    size_t err_len
) {
    if (decoder == NULL) {
        enzo_set_error(err, err_len, "invalid video seek arguments");
        return -1;
    }

    if (!isfinite(seconds) || seconds < 0.0) {
        seconds = 0.0;
    }

    int ret = seek_video_decoder_at(
        decoder,
        seconds,
        stop_flag,
        err,
        err_len
    );
    if (ret != 0) {
        return ret;
    }

    AVFormatContext *format = enzo_input_format(decoder->input);
    decoder->active_backend = ENZO_AUTO;
    decoder->replaying = 0;
    decoder->resume_pts = seconds;
    decoder->seek_target = seconds;
    decoder->has_seek_target = exact != 0;
    decoder->recover_hls_seek = seconds > 0.0 && format->iformat != NULL &&
        av_match_name("hls", format->iformat->name);
    decoder->hls_seek_retries = 0;
    decoder->hls_seek_preroll = 0.0;
    return 0;
}

void enzo_video_decoder_close(EnzoVideoDecoder *decoder) {
    if (decoder == NULL) {
        return;
    }
    if (decoder->sws != NULL) {
        sws_freeContext(decoder->sws);
    }
    close_hw_filter(decoder);
    if (decoder->frame != NULL) {
        av_frame_free(&decoder->frame);
    }
    if (decoder->software_frame != NULL) {
        av_frame_free(&decoder->software_frame);
    }
    if (decoder->filtered_frame != NULL) {
        av_frame_free(&decoder->filtered_frame);
    }
    if (decoder->packet != NULL) {
        av_packet_free(&decoder->packet);
    }
    if (decoder->codec != NULL) {
        avcodec_free_context(&decoder->codec);
    }
    enzo_input_close(&decoder->input);
    free(decoder);
}
