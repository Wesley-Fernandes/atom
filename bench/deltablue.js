// Benchmark DeltaBlue compacto do ATOM.
// Inspirado no classico DeltaBlue (John Maloney e Mario Wolczko),
// com implementacao propria de propagacao incremental de restricoes lineares.

function Strength() {}
Strength.REQUIRED = 0;
Strength.STRONG_DEFAULT = 2;
Strength.NORMAL = 3;
Strength.PREFERRED = 4;

function OrderedCollection() {
  this.elms = [];
}
OrderedCollection.prototype.add = function (elm) {
  this.elms.push(elm);
};
OrderedCollection.prototype.at = function (index) {
  return this.elms[index];
};
OrderedCollection.prototype.size = function () {
  return this.elms.length;
};
OrderedCollection.prototype.remove = function (elm) {
  var index = this.elms.indexOf(elm);
  if (index >= 0) this.elms.splice(index, 1);
};

function Variable(name, value) {
  this.name = name;
  this.value = value === undefined ? 0 : value;
  this.constraints = [];
}
Variable.prototype.toString = function () {
  return "[" + this.name + "=" + this.value + "]";
};

function Constraint(strength, vars) {
  this.strength = strength;
  this.vars = vars;
  this.unsatisfied = false;
}
Constraint.prototype.addToGraph = function () {
  for (var i = 0; i < this.vars.length; i++) {
    this.vars[i].constraints.push(this);
  }
};
Constraint.prototype.removeFromGraph = function () {
  for (var i = 0; i < this.vars.length; i++) {
    var list = this.vars[i].constraints;
    var index = list.indexOf(this);
    if (index >= 0) list.splice(index, 1);
  }
};
Constraint.prototype.propagate = function (changed) {
  return null;
};
Constraint.prototype.destroyConstraint = function () {
  if (planner) planner.removeConstraint(this);
};

function EqualityConstraint(a, b, strength) {
  this.a = a;
  this.b = b;
  Constraint.call(this, strength, [a, b]);
}
EqualityConstraint.prototype = Object.create(Constraint.prototype);
EqualityConstraint.prototype.constructor = EqualityConstraint;
EqualityConstraint.prototype.propagate = function (changed) {
  if (changed === this.a) {
    if (this.b.value !== this.a.value) {
      this.b.value = this.a.value;
      return this.b;
    }
  } else if (changed === this.b) {
    if (this.a.value !== this.b.value) {
      this.a.value = this.b.value;
      return this.a;
    }
  }
  return null;
};

function ScaleConstraint(src, scale, offset, dst, strength) {
  this.src = src;
  this.scale = scale;
  this.offset = offset;
  this.dst = dst;
  Constraint.call(this, strength, [src, scale, offset, dst]);
}
ScaleConstraint.prototype = Object.create(Constraint.prototype);
ScaleConstraint.prototype.constructor = ScaleConstraint;
ScaleConstraint.prototype.propagate = function (changed) {
  if (changed === this.dst) {
    if (this.scale.value !== 0) {
      var nextSrc = (this.dst.value - this.offset.value) / this.scale.value;
      if (this.src.value !== nextSrc) {
        this.src.value = nextSrc;
        return this.src;
      }
    }
    return null;
  }
  var nextDst = this.src.value * this.scale.value + this.offset.value;
  if (this.dst.value !== nextDst) {
    this.dst.value = nextDst;
    return this.dst;
  }
  return null;
};

function StayConstraint(variable, strength) {
  Constraint.call(this, strength, [variable]);
  this.variable = variable;
}
StayConstraint.prototype = Object.create(Constraint.prototype);
StayConstraint.prototype.constructor = StayConstraint;

function EditConstraint(variable, strength) {
  Constraint.call(this, strength, [variable]);
  this.variable = variable;
  this.value = undefined;
}
EditConstraint.prototype = Object.create(Constraint.prototype);
EditConstraint.prototype.constructor = EditConstraint;

function Plan(plannerRef, edits) {
  this.planner = plannerRef;
  this.edits = edits;
}
Plan.prototype.execute = function () {
  var queue = [];
  var head = 0;
  function enqueue(variable) {
    if (!variable._queued) {
      variable._queued = true;
      queue.push(variable);
    }
  }
  for (var i = 0; i < this.edits.size(); i++) {
    var edit = this.edits.at(i);
    if (edit.value !== undefined) {
      edit.variable.value = edit.value;
    }
    enqueue(edit.variable);
  }
  while (head < queue.length) {
    var variable = queue[head++];
    variable._queued = false;
    var constraints = variable.constraints;
    for (var c = 0; c < constraints.length; c++) {
      var changed = constraints[c].propagate(variable);
      if (changed !== null) {
        enqueue(changed);
      }
    }
  }
};

function Planner() {
  this.constraints = [];
}
Planner.prototype.addConstraint = function (constraint) {
  this.constraints.push(constraint);
  constraint.addToGraph();
};
Planner.prototype.removeConstraint = function (constraint) {
  var index = this.constraints.indexOf(constraint);
  if (index >= 0) this.constraints.splice(index, 1);
  constraint.removeFromGraph();
};
Planner.prototype.extractPlanFromConstraints = function (constraints) {
  var edits = new OrderedCollection();
  for (var i = 0; i < constraints.size(); i++) {
    var constraint = constraints.at(i);
    if (constraint instanceof EditConstraint) {
      edits.add(constraint);
    }
  }
  return new Plan(this, edits);
};

var planner = null;

function chainTest(n) {
  planner = new Planner();
  var prev = null;
  var first = null;
  var last = null;
  for (var i = 0; i <= n; i++) {
    var variable = new Variable("v" + i);
    if (prev !== null) {
      planner.addConstraint(new EqualityConstraint(prev, variable, Strength.REQUIRED));
    }
    if (i === 0) first = variable;
    if (i === n) last = variable;
    prev = variable;
  }
  planner.addConstraint(new StayConstraint(last, Strength.STRONG_DEFAULT));
  var edit = new EditConstraint(first, Strength.PREFERRED);
  var edits = new OrderedCollection();
  edits.add(edit);
  planner.addConstraint(edit);
  var plan = planner.extractPlanFromConstraints(edits);
  for (var j = 0; j < 100; j++) {
    first.value = j;
    plan.execute();
    if (last.value !== j) {
      throw new Error("Chain test failed: " + last.value + " != " + j);
    }
  }
  planner.removeConstraint(edit);
}

function projectionTest(n) {
  planner = new Planner();
  var scale = new Variable("scale", 10);
  var offset = new Variable("offset", 1000);
  var src = null;
  var dst = null;
  var dests = new OrderedCollection();
  for (var i = 0; i < n; i++) {
    src = new Variable("src" + i, i);
    dst = new Variable("dst" + i, i);
    dests.add(dst);
    planner.addConstraint(new StayConstraint(src, Strength.NORMAL));
    planner.addConstraint(new ScaleConstraint(src, scale, offset, dst, Strength.REQUIRED));
  }
  change(src, 17);
  if (dst.value !== 1170) throw new Error("Projection 1 failed: " + dst.value);
  change(dst, 1050);
  if (src.value !== 5) throw new Error("Projection 2 failed: " + src.value);
  change(scale, 5);
  for (var j = 0; j < n - 1; j++) {
    if (dests.at(j).value !== j * 5 + 1000) {
      throw new Error("Projection 3 failed: " + dests.at(j).value);
    }
  }
  change(offset, 2000);
  for (var k = 0; k < n - 1; k++) {
    if (dests.at(k).value !== k * 5 + 2000) {
      throw new Error("Projection 4 failed: " + dests.at(k).value);
    }
  }
}

function change(variable, newValue) {
  var edit = new EditConstraint(variable, Strength.PREFERRED);
  edit.value = newValue;
  var edits = new OrderedCollection();
  edits.add(edit);
  var plan = planner.extractPlanFromConstraints(edits);
  for (var i = 0; i < 10; i++) {
    variable.value = newValue;
    plan.execute();
  }
  edit.destroyConstraint();
}

function deltaBlue() {
  chainTest(100);
  projectionTest(100);
}

(function () {
  var WARMUP = 10;
  var REPS = 60;
  for (var w = 0; w < WARMUP; w++) deltaBlue();
  var start = Date.now();
  for (var i = 0; i < REPS; i++) deltaBlue();
  var elapsed = Date.now() - start;
  if (typeof console !== "undefined") console.log("BENCH_MS " + elapsed);
})();
