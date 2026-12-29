def import_local__(root, name):
    """Import the module `name` that is in the directory `root`, given from that of the main module.

    That directory is not where Python looks for modules, and what it would find under
    the same name may be another module.
    """
    # Not at the top: the transpiler puts this function among the variables of the program.
    import hashlib
    import importlib
    import importlib.util
    import os
    import sys
    from importlib.machinery import PathFinder

    def same_file(spec, other):
        if spec is None or not spec.origin:
            return False
        return os.path.realpath(spec.origin) == os.path.realpath(other.origin)

    first, _, rest = name.partition(".")
    # `erg main.er` has no `__file__`, but puts the directory of `main.er` on `sys.path`
    main_file = getattr(sys.modules.get("__main__"), "__file__", None)
    dirs = [os.path.dirname(os.path.realpath(main_file))] if main_file else []
    for dir in dirs + sys.path:
        top = os.path.realpath(os.path.join(dir or os.curdir, root))
        spec = PathFinder.find_spec(first, [top])
        if spec is not None and spec.origin:
            break
    else:
        return importlib.import_module(name)
    # For what the module imports from beside it. At the end, so as not to hide others.
    if top not in sys.path:
        sys.path.append(top)
    if first in sys.modules:
        found = getattr(sys.modules[first], "__spec__", None)
    else:
        found = importlib.util.find_spec(first)
    if same_file(found, spec):
        return importlib.import_module(name)
    # The name is taken by another module
    digest = hashlib.sha256(os.path.realpath(spec.origin).encode("utf-8", "surrogatepass"))
    alias = first + "__" + digest.hexdigest()[:16]
    if alias not in sys.modules:
        spec = importlib.util.spec_from_file_location(
            alias,
            spec.origin,
            submodule_search_locations=spec.submodule_search_locations,
        )
        module = importlib.util.module_from_spec(spec)
        sys.modules[alias] = module
        try:
            spec.loader.exec_module(module)
        except BaseException:
            sys.modules.pop(alias, None)
            raise
    return importlib.import_module(alias + "." + rest if rest else alias)
