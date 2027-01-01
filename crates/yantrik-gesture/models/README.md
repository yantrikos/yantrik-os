# Models (shipped in the image, read from disk, never fetched)

| file | what | size | sha256 |
|---|---|---|---|
| `palm_detection.onnx` | MediaPipe hand detector (BlazePalm, 192x192 in, 2016 anchors out) | 4,589,372 B (4.4 MiB) | `af8e6084ae80204659bf7ca7f5f673ab095264c7ea7e84fc8005a736782dee91` |
| `hand_landmark.onnx` | MediaPipe hand landmark model (224x224 in, 21 points + presence + handedness) | 10,903,205 B (10.4 MiB) | `886ce516b07ae52798b5ea697fefabb2c2f23b618cd2971398cff26638ff0a2b` |

Together 15.5 MB. With ONNX Runtime's shared library (`libonnxruntime.so`, about 35 MB, MIT) the
hand engine is about 50 MB in the image.

## Provenance and licence

* Source: Google's `hand_landmarker.task` bundle
  (`storage.googleapis.com/mediapipe-models/hand_landmarker/hand_landmarker/float16/1/hand_landmarker.task`,
  sha256 `fbc2a30080c3c557093b5ddfc334698132eb341044ccee322ccf8bcf3607cde1`), which holds
  `hand_detector.tflite` and `hand_landmarks_detector.tflite`.
* Licence: **Apache-2.0** (MediaPipe, Google LLC). The licence text is `LICENSE-mediapipe-Apache-2.0`.
  The ONNX files are a format conversion of those weights, under the same licence.
* Conversion (not shipped, run once by a person with Python):

      pip install tf2onnx tensorflow
      unzip hand_landmarker.task
      python -m tf2onnx.convert --tflite hand_detector.tflite --output palm_detection.onnx --opset 15
      python -m tf2onnx.convert --tflite hand_landmarks_detector.tflite --output hand_landmark.onnx --opset 15

  (tf2onnx 1.17.0, tensorflow 2.22.0.) Both models take NHWC float32 RGB in 0..1.
* Not trained on anything of ours and carrying no personal data.

## The comparison (see the issue #1782 report)

* MediaPipe **full** (these files) and MediaPipe **lite** (`palm_detection_lite` + `hand_landmark_lite`
  from the `mediapipe` 0.10.15 wheel, Apache-2.0; 3.9 + 4.1 MB) were measured on the same four
  photographs and two runtimes. Lite is faster; full is steadier. Lite is not shipped.
* The runtimes compared are `tract` (pure Rust, always built) and ONNX Runtime through `ort`
  (feature `ort`, library loaded at run time).

## Runtime library

`ort` is built with `load-dynamic`: nothing is downloaded at build time or run time. The service
looks for `ORT_DYLIB_PATH`, else `share/gesture/libonnxruntime.so` next to its `bin/`; if that is
missing it falls back to tract (slower, see the measurements). ONNX Runtime is MIT licensed
(Microsoft). Packaging the library and these models into the image (`share/gesture`) is the release
script's job and is not part of this spike.
