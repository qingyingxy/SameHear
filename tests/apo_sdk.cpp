// An independent consumer built against the Microsoft Windows SDK. Windows
// resolves both test classes using this EXE's embedded, process-local manifest.
#include <windows.h>
#include <mmreg.h>
#include <ks.h>
#include <ksmedia.h>
#include <audioenginebaseapo.h>
#include <audioengineextensionapo.h>
#include <wrl/client.h>
#include <array>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <thread>
using Microsoft::WRL::ComPtr;

static void check(bool ok, int line) {
    if (!ok) {
        std::fprintf(stderr, "Windows SDK check failed on line %d\n", line);
        std::exit(1);
    }
}
#define TEST(x) check((x), __LINE__)
#define OK(x) do { HRESULT hr_ = (x); if (FAILED(hr_)) { std::fprintf(stderr, "HRESULT 0x%08lX\n", hr_); check(false, __LINE__); } } while (0)

class FloatMono final : public IAudioMediaType {
    LONG refs = 1;
    WAVEFORMATEX wave{ WAVE_FORMAT_IEEE_FLOAT, 1, 48000, 192000, 4, 32, 0 };
public:
    HRESULT STDMETHODCALLTYPE QueryInterface(REFIID id, void** out) override {
        if (!out) return E_POINTER;
        *out = nullptr;
        if (id != __uuidof(IUnknown) && id != __uuidof(IAudioMediaType)) return E_NOINTERFACE;
        *out = static_cast<IAudioMediaType*>(this);
        AddRef();
        return S_OK;
    }
    ULONG STDMETHODCALLTYPE AddRef() override { return InterlockedIncrement(&refs); }
    ULONG STDMETHODCALLTYPE Release() override { return InterlockedDecrement(&refs); }
    HRESULT STDMETHODCALLTYPE IsCompressedFormat(BOOL* out) override { *out = FALSE; return S_OK; }
    HRESULT STDMETHODCALLTYPE IsEqual(IAudioMediaType* other, DWORD* flags) override {
        *flags = other == this ? AUDIOMEDIATYPE_EQUAL_FORMAT_TYPES | AUDIOMEDIATYPE_EQUAL_FORMAT_DATA : 0;
        return *flags ? S_OK : S_FALSE;
    }
    const WAVEFORMATEX* STDMETHODCALLTYPE GetAudioFormat() override { return &wave; }
    HRESULT STDMETHODCALLTYPE GetUncompressedAudioFormat(UNCOMPRESSEDAUDIOFORMAT* f) override {
        *f = {KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, 1, 4, 32, 48000.0f, SPEAKER_FRONT_CENTER};
        return S_OK;
    }
};

static void run(PCWSTR className, bool lab) {
    CLSID id{};
    OK(CLSIDFromString(className, &id));
    FloatMono media;
    {
        ComPtr<IAudioProcessingObject> apo;
        OK(CoCreateInstance(id, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&apo)));
        ComPtr<IAudioProcessingObjectConfiguration> cfg;
        ComPtr<IAudioProcessingObjectRT> rt;
        ComPtr<IAudioSystemEffects2> fx;
        ComPtr<IAudioSystemEffects3> fx3;
        OK(apo.As(&cfg));
        OK(apo.As(&rt));
        OK(apo.As(&fx));
        TEST(SUCCEEDED(apo.As(&fx3)) == lab);
        APO_REG_PROPERTIES* props = nullptr;
        OK(apo->GetRegistrationProperties(&props));
        TEST(props && props->clsid == id && (props->Flags & APO_FLAG_INPLACE));
        CoTaskMemFree(props);
        APOInitSystemEffects3 init{};
        init.APOInit.cbSize = sizeof(init);
        init.APOInit.clsid = id;
        init.AudioProcessingMode = AUDIO_SIGNALPROCESSINGMODE_COMMUNICATIONS;
        OK(apo->Initialize(sizeof(init), reinterpret_cast<BYTE*>(&init)));
        ComPtr<IAudioMediaType> supported;
        OK(apo->IsInputFormatSupported(nullptr, &media, nullptr));
        OK(apo->IsOutputFormatSupported(&media, &media, nullptr));
        TEST(apo->GetLatency(nullptr) == E_POINTER);
        TEST(apo->GetRegistrationProperties(nullptr) == E_POINTER);
        TEST(apo->GetInputChannelCount(nullptr) == E_POINTER);
        OK(apo->IsInputFormatSupported(nullptr, &media, &supported));
        TEST(supported.Get() == &media);
        GUID* effects = nullptr;
        UINT count = 0;
        OK(fx->GetEffectsList(&effects, &count, nullptr));
        TEST(count == (lab ? 1u : 0u));
        CoTaskMemFree(effects);
        APO_CONNECTION_DESCRIPTOR descriptor{APO_CONNECTION_BUFFER_TYPE_ALLOCATED, 0, 480,
            &media, APO_CONNECTION_DESCRIPTOR_SIGNATURE};
        auto d = &descriptor;
        OK(cfg->LockForProcess(1, &d, 1, &d));
        UINT channels = 0;
        OK(apo->GetInputChannelCount(&channels));
        TEST(channels == 1);
        // Driver-style calls on a different MTA thread. No physical endpoint.
        std::thread callback([&] {
            OK(CoInitializeEx(nullptr, COINIT_MULTITHREADED));
            std::array<float, 480> voice{}, result{};
            for (size_t i = 0; i < voice.size(); ++i) voice[i] = static_cast<float>(i) / 512.f;
            APO_CONNECTION_PROPERTY_V2 in{{reinterpret_cast<UINT_PTR>(voice.data()),
                480, BUFFER_VALID, APO_CONNECTION_PROPERTY_V2_SIGNATURE}, 1234567890};
            APO_CONNECTION_PROPERTY_V2 out{{reinterpret_cast<UINT_PTR>(result.data()),
                0, BUFFER_INVALID, APO_CONNECTION_PROPERTY_V2_SIGNATURE}, 0};
            auto src = &in.property;
            auto dst = &out.property;
            TEST(rt->CalcInputFrames(480) == 480 && rt->CalcOutputFrames(480) == 480);
            for (int i = 0; i < 1000; ++i) {
                result.fill(-1.f);
                rt->APOProcess(1, &src, 1, &dst);
                TEST(dst->u32BufferFlags == BUFFER_VALID && dst->u32ValidFrameCount == 480);
                TEST(out.u64QPCTime == in.u64QPCTime && result == voice);
            }
            // Identical property pointers as well as identical sample storage.
            rt->APOProcess(1, &src, 1, &src);
            TEST(src->u32ValidFrameCount == 480 && result == voice);
            CoUninitialize();
        });
        callback.join();
        OK(apo->Reset());
        OK(cfg->UnlockForProcess());
    }
    TEST(media.Release() == 0);
}

int main() {
    static_assert(sizeof(void*) == 8, "Build this probe for Windows x64");
    OK(CoInitializeEx(nullptr, COINIT_MULTITHREADED));
    run(L"{45EE22A2-3E79-490F-B093-977150EBC670}", false);
    run(L"{49F5D053-8226-474D-B9FB-C3B8735E5965}", true);
    CoFreeUnusedLibrariesEx(0, 0);
    CoUninitialize();
    std::puts("PASS: SDK CoCreateInstance, 2 manifest-only classes, 2 x 1000 off-thread blocks, V2 timestamps.");
}
