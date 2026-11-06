#include <windows.h>
#include <dbgeng.h>
#include <dbghelp.h>
#include <cstdio>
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

// UTF-16 throughout: the ANSI copies of the environment and command line lose characters outside the
// active code page (for example in user names under C:\Users).
static std::wstring setting(const wchar_t* key) {
    const DWORD size = GetEnvironmentVariableW(key, nullptr, 0);
    if (!size) return {};
    std::wstring value(size, L'\0');
    const DWORD length = GetEnvironmentVariableW(key, value.data(), size);
    value.resize(length < size ? length : 0);
    return value;
}

// MSVC / CommandLineToArgvW quoting: the child must parse back exactly these arguments. Unquoted paths
// with spaces split argv[0], and the rustup proxy then reports an unknown proxy name instead of building.
static void append_argument(std::wstring& line, const std::wstring& arg) {
    if (!line.empty()) line.push_back(L' ');
    if (!arg.empty() && arg.find_first_of(L" \t\n\v\"") == std::wstring::npos) { line += arg; return; }
    line.push_back(L'"');
    for (auto it = arg.begin();; ++it) {
        size_t backslashes = 0;
        while (it != arg.end() && *it == L'\\') { ++it; ++backslashes; }
        if (it == arg.end()) { line.append(backslashes * 2, L'\\'); break; }
        line.append(*it == L'"' ? backslashes * 2 + 1 : backslashes, L'\\');
        line.push_back(*it);
    }
    line.push_back(L'"');
}

static std::wstring command_line(const std::vector<std::wstring>& args) {
    std::wstring line;
    for (const auto& arg : args) append_argument(line, arg);
    return line;
}

static void status_file(const std::wstring& dir, const char* state, ULONG code = 0) {
    SYSTEMTIME time{}; GetSystemTime(&time);
    std::ofstream out((dir + L"\\debugger-status.json").c_str());
    out << "{\"state\":\"" << state << "\",\"code\":" << code
        << ",\"debuggerPid\":" << GetCurrentProcessId() << ",\"utc\":\"";
    char timestamp[64];
    std::snprintf(timestamp, sizeof timestamp, "%04u-%02u-%02uT%02u:%02u:%02uZ",
        time.wYear,time.wMonth,time.wDay,time.wHour,time.wMinute,time.wSecond);
    out << timestamp << "\"}\n";
}

// Everything this runner starts (Cargo and rustc, the debuggee and its WebView2 processes) inherits the
// job. When Tauri ends the runner, also in the middle of a build, the last job handle closes and the
// system ends them instead of leaving an orphaned Cargo that holds the build directory lock.
// The job handle is deliberately never closed: it must live exactly as long as the runner.
static void join_kill_on_close_job() {
    HANDLE job = CreateJobObjectW(nullptr, nullptr);
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION limits{};
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    if (job && SetInformationJobObject(job, JobObjectExtendedLimitInformation, &limits, sizeof limits)
        && AssignProcessToJobObject(job, GetCurrentProcess())) {
        return;
    }
    const DWORD error = GetLastError();
    if (job) CloseHandle(job);
    std::fprintf(stderr, "[heap-debug] Could not join a kill-on-close job (error %lu); "
        "child processes may outlive this runner.\n", error);
}

// Starts a console child with this runner's standard handles and waits for its full DWORD exit code.
static bool run_and_wait(const std::vector<std::wstring>& args, DWORD& exitCode) {
    std::wstring line = command_line(args);
    STARTUPINFOW startup{};
    startup.cb = sizeof startup;
    startup.dwFlags = STARTF_USESTDHANDLES;
    HANDLE* targets[] = {&startup.hStdInput, &startup.hStdOutput, &startup.hStdError};
    const DWORD sources[] = {STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE};
    for (int i = 0; i < 3; ++i) {
        const HANDLE handle = GetStdHandle(sources[i]);
        if (handle && handle != INVALID_HANDLE_VALUE) {
            SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT);
            *targets[i] = handle;
        }
    }
    PROCESS_INFORMATION process{};
    if (!CreateProcessW(nullptr, line.data(), nullptr, nullptr, TRUE, 0, nullptr, nullptr,
            &startup, &process)) {
        return false;
    }
    CloseHandle(process.hThread);
    const bool waited = WaitForSingleObject(process.hProcess, INFINITE) == WAIT_OBJECT_0
        && GetExitCodeProcess(process.hProcess, &exitCode);
    CloseHandle(process.hProcess);
    return waited;
}

// Debugger-side failures are reported with the HRESULT as exit code, never as a clean application exit.
static int debugger_failed(const std::wstring& dir, const char* step, HRESULT hr) {
    std::printf("[heap-debug] %s failed %08lx\n", step, static_cast<unsigned long>(hr));
    std::fflush(stdout);
    status_file(dir, "debugger-failed", static_cast<ULONG>(hr));
    return static_cast<int>(hr);
}

int wmain(int argc, wchar_t** argv) {
    join_kill_on_close_job();
    const auto dir = setting(L"HM_DEBUG_LOG_DIR");
    const auto exe = setting(L"HM_DEBUG_TARGET");
    const auto cargo = setting(L"HM_DEBUG_CARGO");
    const auto symbolsPath = setting(L"HM_DEBUG_SYMBOL_PATH");
    if (dir.empty() || exe.empty() || cargo.empty() || argc < 2 || std::wstring(argv[1]) != L"run") {
        std::fprintf(stderr, "Expected Tauri cargo-run arguments and diagnostic environment.\n"); return 2;
    }
    std::vector<std::wstring> build{cargo, L"build"};
    std::vector<std::wstring> app{exe};
    bool forApp = false;
    for (int i=2; i<argc; ++i) {
        if (!forApp && std::wstring(argv[i]) == L"--") { forApp = true; continue; }
        (forApp ? app : build).push_back(argv[i]);
    }
    std::puts("[heap-debug] Building the normal Tauri development target.");
    std::fflush(stdout);
    status_file(dir, "building");
    DWORD buildExit = 0;
    if (!run_and_wait(build, buildExit)) {
        std::fprintf(stderr, "[heap-debug] Could not run Cargo (error %lu).\n", GetLastError());
        buildExit = 1;
    }
    if (buildExit != 0) {
        status_file(dir, "build-failed", buildExit);
        // Tauri CLI 2.11.5 desktop::run_dev recognizes a recoverable build failure
        // only when exit 101's LAST stderr line contains "could not compile".
        // Cargo's --locked / dependency errors do not include that phrase. Keep
        // their diagnostics and exit code, then identify the failed build phase
        // so Tauri keeps watching. Never apply this to the application's exit.
        if (buildExit == 101) {
            std::fputs("error: could not compile HearthMate (Cargo build failed; application was not started).\n", stderr);
            std::fflush(stderr);
        }
        return static_cast<int>(buildExit);
    }

    IDebugClient5* client = nullptr;
    IDebugControl4* control = nullptr;
    IDebugSymbols3* symbols = nullptr;
    IDebugSystemObjects* processes = nullptr;
    HRESULT hr = DebugCreate(__uuidof(IDebugClient5), reinterpret_cast<void**>(&client));
    if (FAILED(hr)) return debugger_failed(dir, "DebugCreate", hr);
    auto output = new DebugOutput(); client->SetOutputCallbacks(output); output->Release();
    client->QueryInterface(__uuidof(IDebugControl4), reinterpret_cast<void**>(&control));
    client->QueryInterface(__uuidof(IDebugSymbols3), reinterpret_cast<void**>(&symbols));
    client->QueryInterface(__uuidof(IDebugSystemObjects), reinterpret_cast<void**>(&processes));
    if (!control || !symbols || !processes) return debugger_failed(dir, "QueryInterface", E_NOINTERFACE);
    symbols->SetSymbolPathWide(symbolsPath.c_str());
    symbols->AddSymbolOptions(SYMOPT_LOAD_LINES | SYMOPT_UNDNAME);
    control->AddEngineOptions(DEBUG_ENGOPT_INITIAL_BREAK);
    std::wstring command = command_line(app);
    // Do not set DEBUG_CREATE_PROCESS_NO_DEBUG_HEAP: keep standard debug heap checks.
    hr = client->CreateProcessWide(0, command.data(), DEBUG_ONLY_THIS_PROCESS);
    if (FAILED(hr)) return debugger_failed(dir, "CreateProcess", hr);
    bool initialized = false;
    ULONG exceptions = 0, exitCode = 0, appPid = 0;
    HRESULT failed = S_OK;
    status_file(dir, "starting");
    for (;;) {
        hr = control->WaitForEvent(0, 1000);
        if (hr == S_FALSE || hr == E_PENDING || hr == HRESULT_FROM_WIN32(ERROR_TIMEOUT)) continue;
        if (FAILED(hr)) { failed = hr; break; }
        ULONG type=0, pid=0, tid=0, used=0, descUsed=0;
        alignas(16) unsigned char info[1024]{}; char description[1024]{};
        control->GetLastEventInformation(&type,&pid,&tid,info,sizeof info,&used,
            description,sizeof description,&descUsed);
        std::printf("[heap-debug] event=%lx pid=%lu tid=%lu %s\n",type,pid,tid,description);
        std::fflush(stdout);
        if (!initialized) {
            initialized = true;
            processes->GetCurrentProcessSystemId(&appPid);
            std::printf("[heap-debug] application pid=%lu\n", appPid);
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
                    // The application pid keeps dumps of restarted instances in one session apart.
                    const std::wstring dump = std::wstring(exception->FirstChance ? L".dump /m " : L".dump /ma ")
                        + L"\"" + dir + L"\\fault-" + std::to_wstring(appPid) + L"-" + std::to_wstring(exceptions)
                        + (exception->FirstChance ? L"-first.dmp\"" : L"-fatal.dmp\"");
                    control->ExecuteWide(DEBUG_OUTCTL_THIS_CLIENT,dump.c_str(),DEBUG_EXECUTE_DEFAULT);
                }
                status_file(dir, exception->FirstChance ? "captured-first-chance" : "captured-fatal",code);
            }
            control->SetExecutionStatus(DEBUG_STATUS_GO_NOT_HANDLED);
        } else {
            control->SetExecutionStatus(DEBUG_STATUS_GO);
        }
    }
    const int result = FAILED(failed) ? debugger_failed(dir, "WaitForEvent", failed)
                                      : static_cast<int>(exitCode);
    client->EndSession(DEBUG_END_PASSIVE);
    processes->Release(); symbols->Release(); control->Release();
    client->SetOutputCallbacks(nullptr); client->Release();
    return result;
}
