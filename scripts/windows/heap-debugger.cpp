#include <windows.h>
#include <dbgeng.h>
#include <dbghelp.h>
#include <process.h>
#include <cstdio>
#include <cstdlib>
#include <fstream>
#include <string>
#include <vector>

class DebugOutput final : public IDebugOutputCallbacks {
    LONG refs = 1;
public:
    HRESULT STDMETHODCALLTYPE QueryInterface(REFIID iid, void** out) override {
        if (!out) return E_POINTER;
        *out = nullptr;
        if (iid == __uuidof(IUnknown) || iid == __uuidof(IDebugOutputCallbacks)) {
            *out = static_cast<IDebugOutputCallbacks*>(this); AddRef(); return S_OK;
        }
        return E_NOINTERFACE;
    }
    ULONG STDMETHODCALLTYPE AddRef() override { return InterlockedIncrement(&refs); }
    ULONG STDMETHODCALLTYPE Release() override {
        LONG n = InterlockedDecrement(&refs); if (!n) delete this; return n;
    }
    HRESULT STDMETHODCALLTYPE Output(ULONG, PCSTR text) override {
        std::fputs(text, stdout); std::fflush(stdout); return S_OK;
    }
};

static std::string setting(const char* key) {
    char* value = nullptr; size_t length = 0;
    _dupenv_s(&value, &length, key);
    std::string result = value ? value : "";
    std::free(value); return result;
}

static void status_file(const std::string& dir, const char* state, ULONG code = 0) {
    SYSTEMTIME time{}; GetSystemTime(&time);
    std::ofstream out(dir + "\\debugger-status.json");
    out << "{\"state\":\"" << state << "\",\"code\":" << code
        << ",\"debuggerPid\":" << GetCurrentProcessId() << ",\"utc\":\"";
    char timestamp[64];
    std::snprintf(timestamp, sizeof timestamp, "%04u-%02u-%02uT%02u:%02u:%02uZ",
        time.wYear,time.wMonth,time.wDay,time.wHour,time.wMinute,time.wSecond);
    out << timestamp << "\"}\n";
}

int main(int argc, char** argv) {
    const auto dir = setting("HM_DEBUG_LOG_DIR");
    const auto exe = setting("HM_DEBUG_TARGET");
    const auto cargo = setting("HM_DEBUG_CARGO");
    const auto symbolsPath = setting("HM_DEBUG_SYMBOL_PATH");
    if (dir.empty() || exe.empty() || cargo.empty() || argc < 2 || std::string(argv[1]) != "run") {
        std::fprintf(stderr, "Expected Tauri cargo-run arguments and diagnostic environment.\n"); return 2;
    }
    std::vector<std::string> build{cargo, "build"};
    std::vector<std::string> appArgs;
    bool app = false;
    for (int i=2; i<argc; ++i) {
        if (!app && std::string(argv[i]) == "--") { app = true; continue; }
        (app ? appArgs : build).push_back(argv[i]);
    }
    std::vector<const char*> buildArgv;
    for (const auto& arg : build) buildArgv.push_back(arg.c_str());
    buildArgv.push_back(nullptr);
    std::puts("[heap-debug] Building the normal Tauri development target.");
    std::fflush(stdout);
    status_file(dir, "building");
    const intptr_t compiled = _spawnv(_P_WAIT, cargo.c_str(), buildArgv.data());
    if (compiled != 0) {
        const int code = compiled < 0 ? 1 : static_cast<int>(compiled);
        status_file(dir, "build-failed", static_cast<ULONG>(code));
        // Tauri CLI 2.11.5 desktop::run_dev recognizes a recoverable build failure
        // only when exit 101's LAST stderr line contains "could not compile".
        // Cargo's --locked / dependency errors do not include that phrase. Keep
        // their diagnostics and exit code, then identify the failed build phase
        // so Tauri keeps watching. Never apply this to the application's exit.
        if (code == 101) {
            std::fputs("error: could not compile HearthMate (Cargo build failed; application was not started).\n", stderr);
            std::fflush(stderr);
        }
        return code;
    }

    IDebugClient* client = nullptr;
    IDebugControl* control = nullptr;
    IDebugSymbols* symbols = nullptr;
    HRESULT hr = DebugCreate(__uuidof(IDebugClient), reinterpret_cast<void**>(&client));
    if (FAILED(hr)) return 1;
    auto output = new DebugOutput(); client->SetOutputCallbacks(output); output->Release();
    client->QueryInterface(__uuidof(IDebugControl), reinterpret_cast<void**>(&control));
    client->QueryInterface(__uuidof(IDebugSymbols), reinterpret_cast<void**>(&symbols));
    if (!control || !symbols) return 1;
    symbols->SetSymbolPath(symbolsPath.c_str());
    symbols->AddSymbolOptions(SYMOPT_LOAD_LINES | SYMOPT_UNDNAME);
    control->AddEngineOptions(DEBUG_ENGOPT_INITIAL_BREAK);
    std::string command = "\"" + exe + "\"";
    for (const auto& arg : appArgs) command += " \"" + arg + "\"";
    // Do not set DEBUG_CREATE_PROCESS_NO_DEBUG_HEAP: keep standard debug heap checks.
    hr = client->CreateProcess(0, command.data(), DEBUG_ONLY_THIS_PROCESS);
    if (FAILED(hr)) { std::printf("CreateProcess failed %08lx\n", hr); return 1; }
    bool initialized = false;
    ULONG exceptions = 0, exitCode = 0;
    status_file(dir, "starting");
    for (;;) {
        hr = control->WaitForEvent(0, 1000);
        if (hr == S_FALSE || hr == E_PENDING || hr == HRESULT_FROM_WIN32(ERROR_TIMEOUT)) continue;
        if (FAILED(hr)) { std::printf("[heap-debug] WaitForEvent ended %08lx\n", hr); break; }
        ULONG type=0, pid=0, tid=0, used=0, descUsed=0;
        alignas(16) unsigned char info[1024]{}; char description[1024]{};
        control->GetLastEventInformation(&type,&pid,&tid,info,sizeof info,&used,
            description,sizeof description,&descUsed);
        std::printf("[heap-debug] event=%lx pid=%lu tid=%lu %s\n",type,pid,tid,description);
        std::fflush(stdout);
        if (!initialized) {
            initialized = true;
            control->Execute(DEBUG_OUTCTL_THIS_CLIENT,
                "sxe av; sxe 0xc0000374; sxe 0xc0000409; sxe epr; dt ntdll!_PEB @$peb NtGlobalFlag",
                DEBUG_EXECUTE_DEFAULT);
            status_file(dir, "running-with-debug-heap");
            control->SetExecutionStatus(DEBUG_STATUS_GO);
            continue;
        }
        if (type == DEBUG_EVENT_EXIT_PROCESS) {
            exitCode = reinterpret_cast<DEBUG_LAST_EVENT_INFO_EXIT_PROCESS*>(info)->ExitCode;
            status_file(dir, "exited", exitCode); break;
        }
        if (type == DEBUG_EVENT_EXCEPTION) {
            const auto* exception = reinterpret_cast<DEBUG_LAST_EVENT_INFO_EXCEPTION*>(info);
            const ULONG code = exception->ExceptionRecord.ExceptionCode;
            if (code == EXCEPTION_ACCESS_VIOLATION || code == 0xc0000374 || code == 0xc0000409
                || code == EXCEPTION_BREAKPOINT) {
                ++exceptions;
                std::printf("[heap-debug] CAPTURE %lu code=%08lx firstChance=%lu address=%llx\n",
                    exceptions,code,exception->FirstChance,exception->ExceptionRecord.ExceptionAddress);
                control->Execute(DEBUG_OUTCTL_THIS_CLIENT,".ecxr; .exr -1; kv 80",DEBUG_EXECUTE_DEFAULT);
                if (!exception->FirstChance || exceptions <= 4) {
                    const std::string dump = ".dump " + std::string(exception->FirstChance ? "/m " : "/ma ")
                        + "\"" + dir + "\\fault-" + std::to_string(exceptions)
                        + (exception->FirstChance ? "-first.dmp\"" : "-fatal.dmp\"");
                    control->Execute(DEBUG_OUTCTL_THIS_CLIENT,dump.c_str(),DEBUG_EXECUTE_DEFAULT);
                }
                status_file(dir, exception->FirstChance ? "captured-first-chance" : "captured-fatal",code);
            }
            control->SetExecutionStatus(DEBUG_STATUS_GO_NOT_HANDLED);
        } else {
            control->SetExecutionStatus(DEBUG_STATUS_GO);
        }
    }
    client->EndSession(DEBUG_END_PASSIVE);
    symbols->Release(); control->Release(); client->SetOutputCallbacks(nullptr); client->Release();
    return static_cast<int>(exitCode);
}
