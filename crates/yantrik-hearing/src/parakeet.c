// Use the SDK's own structure layout. Never pass the recognizer or an SDK
// string over the pipe. Only the model lives across requests.
#include <sherpa-onnx/c-api/c-api.h>
#include <string.h>

typedef const SherpaOnnxOfflineRecognizer Model;

Model *hearing_open(void) {
    SherpaOnnxOfflineRecognizerConfig config = {0};
    config.feat_config.sample_rate = 16000;
    config.feat_config.feature_dim = 128;
    config.model_config.transducer.encoder = "/model/encoder.int8.onnx";
    config.model_config.transducer.decoder = "/model/decoder.int8.onnx";
    config.model_config.transducer.joiner = "/model/joiner.int8.onnx";
    config.model_config.tokens = "/model/tokens.txt";
    config.model_config.model_type = "nemo_transducer";
    config.model_config.provider = "cpu";
    config.model_config.num_threads = 2;
    config.decoding_method = "greedy_search";
    return SherpaOnnxCreateOfflineRecognizer(&config);
}

void hearing_close(Model *model) {
    SherpaOnnxDestroyOfflineRecognizer(model);
}

size_t hearing_decode(Model *model, const float *pcm, int32_t n, uint8_t *out, size_t cap) {
    const SherpaOnnxOfflineStream *stream = SherpaOnnxCreateOfflineStream(model);
    if (!stream) return 0;
    SherpaOnnxAcceptWaveformOffline(stream, 16000, pcm, n);
    SherpaOnnxDecodeOfflineStream(model, stream);
    const SherpaOnnxOfflineRecognizerResult *r = SherpaOnnxGetOfflineStreamResult(stream);
    size_t len = 0;
    if (r) {
        if (r->text) {
            while (len < cap && r->text[len]) ++len;
            if (len < cap || r->text[len] == 0) memcpy(out, r->text, len);
            else len = 0;
        }
        SherpaOnnxDestroyOfflineRecognizerResult(r);
    }
    SherpaOnnxDestroyOfflineStream(stream);
    return len;
}
