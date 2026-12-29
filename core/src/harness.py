# Runs inside the sandbox. Reads a task as JSON: some code, and maybe a function to call.
import contextlib, io, json, linecache, math, signal, sys, traceback

NAME = "solution.py"
SECONDS = 2


class TooSlow(BaseException):
    pass


def late(*_):
    raise TooSlow


def plain(v):
    """A value as JSON, so that values from different runs can be compared."""
    if hasattr(v, "dtype") and hasattr(v, "tolist"):
        v = v.tolist()
    if v is None or isinstance(v, (bool, str)):
        return v
    if isinstance(v, int):
        return v if abs(v) < 2**53 else {"int": str(v)}
    if isinstance(v, float):
        return v if math.isfinite(v) else {"float": repr(v)}
    if isinstance(v, (list, tuple)):
        return [plain(x) for x in v]
    if isinstance(v, (set, frozenset)):
        return {"set": sorted((plain(x) for x in v), key=json.dumps)}
    if isinstance(v, dict):
        return {"dict": sorted(([plain(k), plain(x)] for k, x in v.items()), key=json.dumps)}
    raise TypeError(f"it returned a {type(v).__name__}, which can't be compared")


def explain(e):
    """The error, with only the lines of the code that was given."""
    if isinstance(e, TooSlow):
        return f"Too slow: stopped after {SECONDS} seconds"
    if isinstance(e, SystemExit):
        return "The code called exit"
    about = traceback.TracebackException.from_exception(e, limit=-30)
    lines = [f"line {f.lineno}: {f.line}" for f in about.stack if f.filename == NAME][-4:]
    return "\n".join(lines + ["".join(about.format_exception_only()).strip()])[-1500:]


task = json.load(sys.stdin)
sys.stdin = io.StringIO()
code = task["code"]
linecache.cache[NAME] = (len(code), None, code.splitlines(True), NAME)
space = {"__name__": "__main__"}

if task.get("function") is None:
    try:
        exec(compile(code, NAME, "exec"), space)
    except BaseException as e:
        sys.stdout.flush()
        print(explain(e), file=sys.stderr)
    sys.exit()

results, mark = sys.stdout, task["mark"]


def report(**what):
    # In case the code left its own line unfinished.
    results.write("\n" + mark + json.dumps(what) + "\n")
    results.flush()


def attempt(run):
    printed = io.StringIO()
    try:
        signal.setitimer(signal.ITIMER_REAL, SECONDS)
        try:
            with contextlib.redirect_stdout(printed):
                value = run()
                about = {"value": plain(value), "shown": repr(value)[:300]}
        finally:
            signal.setitimer(signal.ITIMER_REAL, 0)
    except BaseException as e:
        about = {"error": explain(e)}
    return {**about, "printed": printed.getvalue()[:2000]}


signal.signal(signal.SIGALRM, late)


def load():
    exec(compile(code, NAME, "exec"), space)
    if not callable(space.get(task["function"])):
        raise NameError(f"there is no function called {task['function']}")


loaded = attempt(load)
report(**loaded)
if "error" not in loaded:
    for args in task["args"]:
        def call():
            # What the arguments may use, apart from what the code changed.
            given = {}
            with contextlib.suppress(ImportError):
                if "np." in args:
                    import numpy
                    given["np"] = numpy
            return space[task["function"]](*eval(f"({args}\n,)" if args.strip() else "()", given))
        report(**attempt(call))
