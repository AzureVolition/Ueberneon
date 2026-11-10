#!/usr/bin/env python3
"""SymPy verification sidecar.

Protoc这是一个行分隔 JSON 的 stdin/stdout 服务，由 Rust 侧长驻拉起一次，
之后每次校验只需几十毫秒（不必反复付 Python 启动 + import sympy 的代价）。

启动时先输出一行 hello：
    {"ready": true, "sympy": "1.12"}   或   {"ready": false, "error": "..."}

之后每行一个请求，每行一个响应，靠 id 对应：
    -> {"id": 1, "kind": "equivalence", "left": "(a+b)*x", "right": "a*x+b*x"}
    <- {"id": 1, "status": "verified"}

安全：表达式解析走 parse_expr，并把 global_dict/local_dict 收窄到只有
Symbol/Integer/Float 与少量常量，禁掉 __builtins__。否则 sympify 会 eval
用户字符串，等于把公式当成代码执行。
"""

import json
import sys


def emit(payload):
    sys.stdout.write(json.dumps(payload, ensure_ascii=False) + "\n")
    sys.stdout.flush()


def build_namespace():
    import sympy

    names = {
        "__builtins__": {},
        "Symbol": sympy.Symbol,
        "Integer": sympy.Integer,
        "Float": sympy.Float,
        "Rational": sympy.Rational,
        "pi": sympy.pi,
        "oo": sympy.oo,
        # `I` and `E` are deliberately NOT bound: in linear algebra they are the
        # identity matrix and a matrix name far more often than the imaginary
        # unit and Euler's number. Treating them as symbols is the safer default.
    }
    # Common functions, explicitly enumerated: no attribute access, no calls to
    # anything the user string names.
    for name in (
        "sqrt", "exp", "log", "sin", "cos", "tan", "cot", "sec", "csc",
        "asin", "acos", "atan", "sinh", "cosh", "tanh", "Abs", "sign",
    ):
        names[name] = getattr(sympy, name)
    return names


# Greek letters must become identifier-safe ASCII names. `\lambda` in particular
# cannot stay "lambda": that is a Python keyword, so parse_expr fails with
# "invalid syntax" on the single most common eigenvalue formula.
GREEK = {
    "\u03b1": "alpha", "\u03b2": "beta", "\u03b3": "gamma", "\u03b4": "delta",
    "\u03b5": "epsilon", "\u03b6": "zeta", "\u03b7": "eta", "\u03b8": "theta",
    "\u03b9": "iota", "\u03ba": "kappa", "\u03bb": "lam", "\u03bc": "mu",
    "\u03bd": "nu", "\u03be": "xi", "\u03c0": "pi", "\u03c1": "rho",
    "\u03c3": "sigma", "\u03c4": "tau", "\u03c5": "upsilon", "\u03c6": "phi",
    "\u03c7": "chi", "\u03c8": "psi", "\u03c9": "omega",
    "\u0393": "Gamma", "\u0394": "Delta", "\u0398": "Theta", "\u039b": "Lambda",
    "\u039e": "Xi", "\u03a0": "Pi", "\u03a3": "Sigma", "\u03a6": "Phi",
    "\u03a8": "Psi", "\u03a9": "Omega",
}

LATEX_GREEK = {
    "\\lambda": "lam", "\\mu": "mu", "\\alpha": "alpha", "\\beta": "beta",
    "\\gamma": "gamma", "\\delta": "delta", "\\epsilon": "epsilon",
    "\\theta": "theta", "\\pi": "pi", "\\sigma": "sigma", "\\phi": "phi",
    "\\psi": "psi", "\\omega": "omega", "\\rho": "rho", "\\tau": "tau",
    "\\Delta": "Delta", "\\Sigma": "Sigma", "\\Omega": "Omega",
    "\\Lambda": "Lambda",
}

# Unicode operators that are not Python syntax.
OPERATORS = {
    "\u00d7": "*", "\u00b7": "*", "\u00f7": "/", "\u2212": "-",
    "\u221a": "sqrt", "\u2192": "", "\u21d2": "", "\u2264": "<=",
    "\u2265": ">=", "\u2260": "!=", "\u2248": "=",
}


def normalize(text):
    """Make a model-written expression parseable, without changing its meaning."""
    if not isinstance(text, str):
        raise ValueError("表达式必须是字符串")
    out = text
    for key, value in LATEX_GREEK.items():
        out = out.replace(key, value)
    for key, value in GREEK.items():
        out = out.replace(key, value)
    for key, value in OPERATORS.items():
        out = out.replace(key, value)
    return out


def parse(text, namespace):
    """Parse an expression with a locked-down namespace."""
    from sympy.parsing.sympy_parser import (
        convert_xor,
        parse_expr,
        standard_transformations,
    )

    # Reject anything that smells like an escape attempt before parsing. The
    # namespace already blocks it, but a clear message beats "name 'Function' is
    # not defined".
    if not isinstance(text, str) or not text.strip():
        raise ValueError("空表达式")
    if len(text) > 2000:
        raise ValueError("表达式过长")
    if "__" in text or "." in text:
        raise ValueError("表达式含不允许的语法（属性访问或 dunder）")
    text = normalize(text)

    # Implicit multiplication is disabled on purpose, so `2x` is a syntax error.
    # Say so, instead of surfacing a bare "invalid syntax".
    import re as _re

    if _re.search(r"\d\s*[A-Za-z]", text):
        raise ValueError("疑似隐式乘法（如 2x）：请写成 2*x")

    # Unknown function calls are almost always matrix/operator maths (`det`,
    # `rank`, `ker`…), which scalar symbolic computation cannot verify anyway.
    allowed = {
        "sqrt", "exp", "log", "sin", "cos", "tan", "cot", "sec", "csc",
        "asin", "acos", "atan", "sinh", "cosh", "tanh", "Abs", "sign",
    }
    for name in _re.findall(r"([A-Za-z_][A-Za-z_0-9]*)\s*\(", text):
        if name not in allowed:
            raise ValueError(
                f"不支持的函数 {name}：验证器只做标量代数（支持 + - * / ** 与 "
                + "、".join(sorted(allowed))
                + "）；矩阵/算子相关步骤请勿提供 check"
            )

    # No implicit multiplication on purpose: it splits unrecognised
    # multi-letter identifiers into single letters, so `lam` (λ) would become
    # l*a*m and every Greek-letter formula would verify against nonsense.
    # The prompt asks the model to write explicit `*`.
    transformations = standard_transformations + (convert_xor,)
    return parse_expr(
        text,
        local_dict={},
        global_dict=namespace,
        transformations=transformations,
        evaluate=True,
    )


def real_namespace():
    """Namespace whose Symbols are declared real.

    Textbook algebra is almost always over the reals, so `sqrt(x**2) = Abs(x)`
    only holds under that assumption. Retrying in the real domain turns a false
    "rejected" into a correct "verified".
    """
    import sympy

    names = build_namespace()
    names["Symbol"] = lambda name, **kw: sympy.Symbol(name, real=True)
    return names


def handle(req, namespace):
    import sympy

    kind = req.get("kind")

    if kind == "equivalence":
        left = parse(req.get("left"), namespace)
        right = parse(req.get("right"), namespace)
        diff = sympy.simplify(left - right)
        if diff == 0:
            return {"status": "verified", "detail": "两边之差化简为 0"}
        # Try a harder pass before rejecting.
        diff2 = sympy.simplify(sympy.expand(left) - sympy.expand(right))
        if diff2 == 0:
            return {"status": "verified", "detail": "展开后差为 0"}

        # Second chance in the real domain (see real_namespace).
        try:
            real = real_namespace()
            left_real = parse(req.get("left"), real)
            right_real = parse(req.get("right"), real)
            if sympy.simplify(left_real - right_real) == 0:
                return {
                    "status": "verified",
                    "detail": "在实数域下两边相等（原式在复数域不成立）",
                }
        except Exception:
            pass

        return {"status": "rejected", "detail": "两边之差化简为 " + str(diff)}

    if kind == "identity":
        expr = parse(req.get("expr"), namespace)
        simplified = sympy.simplify(expr)
        if simplified == 0:
            return {"status": "verified", "detail": "恒等于 0"}
        return {"status": "rejected", "detail": "化简为 " + str(simplified)}

    if kind == "satisfies":
        equation = parse(req.get("equation"), namespace)
        subs = {}
        for item in req.get("solution") or []:
            subs[parse(item.get("symbol"), namespace)] = parse(item.get("value"), namespace)
        reduced = sympy.simplify(equation.subs(subs))
        if reduced == 0 or reduced is sympy.true:
            return {"status": "verified", "detail": "代入后成立"}
        return {"status": "rejected", "detail": "代入后为 " + str(reduced)}

    if kind == "counterexample":
        # Brute force over a small integer grid. Cheap, and a single hit is a
        # definitive refutation.
        expr = parse(req.get("expr"), namespace)
        from sympy.core.relational import Rel

        if not isinstance(expr, Rel):
            return {
                "status": "error",
                "detail": "反例搜索需要命题（如 x**2 >= 0），收到的是表达式",
            }
        variables = sorted(expr.free_symbols, key=lambda s: s.name)
        if not variables:
            return {"status": "error", "detail": "没有自由变量，无法搜索反例"}
        if len(variables) > 3:
            return {"status": "error", "detail": "变量太多，放弃搜索"}
        from itertools import product

        for values in product(range(-3, 4), repeat=len(variables)):
            subs = dict(zip(variables, values))
            try:
                if sympy.simplify(expr.subs(subs)) is sympy.false:
                    return {
                        "status": "rejected",
                        "detail": "反例：" + ", ".join(
                            f"{k}={v}" for k, v in subs.items()
                        ),
                    }
            except Exception:
                continue
        return {"status": "unverified", "detail": "在 -3..3 网格内未找到反例"}

    return {"status": "error", "detail": f"未知的 kind: {kind}"}


def main():
    try:
        import sympy
    except Exception as exc:  # noqa: BLE001
        emit({"ready": False, "error": f"sympy 未安装: {exc}"})
        return
    try:
        namespace = build_namespace()
    except Exception as exc:  # noqa: BLE001
        emit({"ready": False, "error": f"初始化失败: {exc}"})
        return

    emit({"ready": True, "sympy": sympy.__version__})

    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            req = json.loads(line)
        except Exception as exc:  # noqa: BLE001
            emit({"id": None, "status": "error", "detail": f"JSON 解析失败: {exc}"})
            continue
        request_id = req.get("id")
        try:
            result = handle(req, namespace)
        except Exception as exc:  # noqa: BLE001
            result = {"status": "error", "detail": str(exc)}
        result["id"] = request_id
        emit(result)


if __name__ == "__main__":
    main()
