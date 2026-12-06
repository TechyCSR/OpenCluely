# Local Speech-to-Text Models

OpenCluely can change speech into text on your own computer, with no API key and no cloud cost. You have three choices:

| Choice | Where the model runs | What you do |
| --- | --- | --- |
| Built-in offline models | Inside the app, on the CPU | Download a model in Settings |
| Your own whisper.cpp model | Inside the app, on the CPU | Add a `.bin` model file |
| Local STT server | A server that you start (CPU or GPU) | Start the server, then type its address in Settings |

All the settings are in **Settings -> Audio & Whisper**.

## 1. Built-in offline models

1. Set **Voice Recognition Engine** to **Offline Voice (No API Key)**.
2. In **Offline Voice Models**, click **Download** on a model.
3. When the download is complete, click **Select** on the model.

| Model | Size | Use it when |
| --- | --- | --- |
| `base.en.q5_1` | about 60 MB | You want the fastest model (English only) |
| `small.q5_0` | about 190 MB | You want good accuracy on most laptops (all languages) |
| `large-v3-turbo-q5_0` | about 574 MB | You have a fast CPU and want the best accuracy |

## 2. Add your own whisper.cpp model

The app can use any **whisper.cpp GGML model file** (`ggml-*.bin`): a larger model, a smaller quantized model, a distilled model, or a model that is tuned for your language. The app reads the start of the file and shows only whisper.cpp models in the list.

### Where to get a model

The whisper.cpp project gives ready-made files at <https://huggingface.co/ggerganov/whisper.cpp/tree/main>. The download link of each file is:

```text
https://huggingface.co/ggerganov/whisper.cpp/resolve/main/<file name>
```

| File | Size | Notes |
| --- | --- | --- |
| `ggml-tiny.en-q5_1.bin` | 32 MB | Very fast, English only, low accuracy |
| `ggml-base-q5_1.bin` | 60 MB | Fast, all languages |
| `ggml-small.en-q5_1.bin` | 190 MB | English only |
| `ggml-medium.en-q5_0.bin` | 539 MB | Good English accuracy, slower on a CPU |
| `ggml-medium-q5_0.bin` | 539 MB | Good accuracy, all languages |
| `ggml-large-v3-q5_0.bin` | 1.08 GB | Best accuracy, slow on a CPU |
| `ggml-large-v3-turbo-q8_0.bin` | 874 MB | Near-best accuracy, faster than large-v3 |
| `ggml-large-v3.bin` | 3.1 GB | Full size, needs a lot of memory |

- A name with `.en` is an English-only model. It always writes English.
- `q5_0`, `q5_1` and `q8_0` are quantized (smaller) files. They are faster and use less memory, with a small loss of accuracy.
- The built-in engine runs on the CPU. For `medium` and `large` models, a local server with a GPU (section 4) is much faster.

To convert your own model to GGML, use the scripts in <https://github.com/ggml-org/whisper.cpp/tree/master/models>: `convert-h5-to-ggml.py` for a Hugging Face Transformers model, and `convert-pt-to-ggml.py` for an OpenAI `.pt` model.

### Three ways to add a model

In **Offline Voice Models**, find the **Add Your Own Model** panel.

**A. Add a file from this PC**

1. In File Explorer, hold **Shift**, right-click the `.bin` file, and click **Copy as path**.
2. Paste the path into the file path field. The quotes are OK.
3. Click **Add File**.

If the file is on the same drive as the models folder, the app makes a hard link (it uses no more disk space). If not, the app copies the file.

**B. Download from a link**

1. Paste a download link that ends in `.bin` into the link field.
2. Click **Download**. You can pause, resume or cancel the download.

A Hugging Face page link (`.../blob/main/ggml-medium-q5_0.bin`) is changed to its file link (`.../resolve/main/ggml-medium-q5_0.bin`) automatically. After the download, the app checks the file. If it is not a whisper.cpp model, the app deletes it and shows an error.

**C. Copy the file into the models folder**

1. Click **Open Models Folder**. On Windows, the folder is `%LOCALAPPDATA%\dev.opencluely.app\models`.
2. Copy the `.bin` file into this folder.
3. Click **Refresh List**.

### Use the model

1. Click **Select** on the model in the list. An added model shows **Added**.
2. Set **Voice Recognition Engine** to **Offline Voice (No API Key)**.
3. Set **Speech Language** (section 3).

File name rules: the name must end in `.bin` and can have letters, digits, spaces and `. - _ ( ) +`. The app changes other characters to `_` when it adds a file. The names of the built-in models and of the voice-activity file (`ggml-silero-*.bin`) are reserved.

To remove an added model, click **Open Models Folder** and delete its file. Then click **Refresh List**.

## 3. Speech language

**Speech Language** tells the model which language people speak.

- Type a Whisper language code, for example `en`, `ta`, `hi`, `te`, `es`, or a language name such as `tamil`.
- Type `auto` to let the model find the language. Auto detection takes a little more time for each sentence.
- A locale such as `pt-BR` is used as `pt`. An unknown value is used as English.

Offline Voice, Local STT Server, Groq and Gemini Live use this setting. Azure needs a locale such as `en-US`.

## 4. Local STT server

Use a server when you want a GPU, a model that is not a whisper.cpp file (for example faster-whisper), or one server for several computers.

1. Set **Voice Recognition Engine** to **Local STT Server (Your Model)**.
2. Type the server address in **Local STT Server Address**.
3. Type the **Model Name** if the server needs one.
4. If the server needs an API key, type it and click **Save**. The key is stored in Windows Credential Manager. Most local servers need no key.

For each spoken turn, the app sends one HTTP `POST` with a 16 kHz mono WAV file (multipart field `file`) and these fields: `response_format=json`, `temperature=0`, `language` (not sent for `auto`) and `model` (only when you set one). The app reads the `text` field of a JSON reply, or the full reply when it is plain text.

### Option A: whisper.cpp server on Windows (CPU or NVIDIA GPU)

1. Open <https://github.com/ggml-org/whisper.cpp/releases>. The main releases have no Windows files, so find the newest pre-release build that has files (its name is like `b5907`).
2. Download one file:
   - `whisper-bin-x64.zip` (about 9 MB) for the CPU.
   - `whisper-bin-win-cuda-12.4.0-x64.zip` (about 740 MB) for an NVIDIA GPU. It includes the CUDA runtime files. You need a current NVIDIA driver.
3. Unzip the file. `whisper-server.exe` is in the `Release` folder.
4. In PowerShell, start the server with a model from the app's models folder:

   ```powershell
   cd C:\path\to\unzipped\Release
   .\whisper-server.exe -m "$env:LOCALAPPDATA\dev.opencluely.app\models\ggml-large-v3-turbo-q5_0.bin" -l auto
   ```

5. In the app, set the address to `http://127.0.0.1:8080/inference` (this is the default) and keep **Model Name** empty.

The server listens on `127.0.0.1:8080` by default. Use `--host` and `--port` to change them, and `--inference-path` to change `/inference`. The `-l` value is used when the app sends no language.

To test the server without the app:

```powershell
curl.exe http://127.0.0.1:8080/inference -F file=@sample.wav -F response_format=json
```

### Option B: Speaches (faster-whisper models, with Docker)

[Speaches](https://speaches.ai/) runs faster-whisper models behind an OpenAI-style API.

1. Start the server.

   CPU:

   ```powershell
   docker run --rm --detach --publish 8000:8000 --name speaches --volume hf-hub-cache:/home/ubuntu/.cache/huggingface/hub ghcr.io/speaches-ai/speaches:latest-cpu
   ```

   NVIDIA GPU:

   ```powershell
   docker run --rm --detach --publish 8000:8000 --name speaches --volume hf-hub-cache:/home/ubuntu/.cache/huggingface/hub --gpus=all ghcr.io/speaches-ai/speaches:latest-cuda
   ```

2. Download a model into the server (one time):

   ```powershell
   curl.exe -X POST http://localhost:8000/v1/models/Systran/faster-whisper-small
   ```

3. In the app, set the address to `http://127.0.0.1:8000/v1/audio/transcriptions` and **Model Name** to `Systran/faster-whisper-small`.

Other model names are `Systran/faster-distil-whisper-small.en` (fast, English only) and `Systran/faster-whisper-large-v3`.

### Option C: other servers

Any server that accepts `POST` with a multipart `file` and replies with `{"text": "..."}` works, for example a server with the OpenAI path `/v1/audio/transcriptions`. Type its full address, and the model name that it expects.

### Privacy

The app sends audio only to the address that you type. Use `127.0.0.1` or `localhost` to keep the audio on this PC. An address on your network sends the audio over that network.

## 5. Troubleshooting

| Message or problem | What to do |
| --- | --- |
| `... is not a whisper.cpp GGML model` | The file is a different format (for example `.gguf`, `.safetensors`, or a faster-whisper folder). Use a `ggml-*.bin` file, convert the model, or use a local server. |
| `A model named ... is already in the models folder` | Delete or rename the old file in the models folder, then add the model again. |
| `Your added voice model ... is not in the models folder` | The file was moved or deleted. Add it again, or select another model. |
| `Local STT server did not answer ... Check that the server runs.` | Start the server. Check the address and the port. Check that a firewall does not block the port. |
| `Local STT server HTTP 404` | The path is wrong. The whisper.cpp server uses `/inference`. OpenAI-style servers use `/v1/audio/transcriptions`. |
| `Local STT server HTTP 4xx` or `5xx` with a model message | Check the model name. For Speaches, download the model first (Option B, step 2). |
| The text is in the wrong language | Set **Speech Language**. Models with `.en` in the name write English only. |
| Captions come slowly | Use a smaller or quantized model, or a local server with a GPU. |

## Settings file

The app saves these values in `%APPDATA%\dev.opencluely.app\settings.json`. You do not need to change the file by hand.

| Key | Values |
| --- | --- |
| `sttEngine` | `local_whisper` for the built-in engine, `local_server` for a local server |
| `whisperModel` | `base.en.q5_1`, `small.q5_0`, `large-v3-turbo-q5_0`, or `custom:<file name>` for an added model |
| `whisperLanguage` | A language code, a language name, or `auto` |
| `localSttUrl` | The server address. Default: `http://127.0.0.1:8080/inference` |
| `localSttModel` | The model name for the server. Empty sends no model field. |
