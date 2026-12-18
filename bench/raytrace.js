"use strict";

// Benchmark RayTrace compacto do ATOM.
// Cena com plano, duas esferas e duas luzes, com sombras e reflexo.

function Vector(x, y, z) {
  this.x = x;
  this.y = y;
  this.z = z;
}
Vector.prototype.add = function (v) {
  return new Vector(this.x + v.x, this.y + v.y, this.z + v.z);
};
Vector.prototype.sub = function (v) {
  return new Vector(this.x - v.x, this.y - v.y, this.z - v.z);
};
Vector.prototype.scale = function (s) {
  return new Vector(this.x * s, this.y * s, this.z * s);
};
Vector.prototype.dot = function (v) {
  return this.x * v.x + this.y * v.y + this.z * v.z;
};
Vector.prototype.length = function () {
  return Math.sqrt(this.dot(this));
};
Vector.prototype.norm = function () {
  var len = this.length();
  if (len === 0) return new Vector(0, 0, 0);
  return this.scale(1 / len);
};

function Color(r, g, b) {
  this.r = r;
  this.g = g;
  this.b = b;
}
Color.prototype.add = function (c) {
  return new Color(this.r + c.r, this.g + c.g, this.b + c.b);
};
Color.prototype.multiply = function (c) {
  return new Color(this.r * c.r, this.g * c.g, this.b * c.b);
};
Color.prototype.scale = function (s) {
  return new Color(this.r * s, this.g * s, this.b * s);
};
Color.prototype.clamp = function () {
  return new Color(
    Math.min(1, Math.max(0, this.r)),
    Math.min(1, Math.max(0, this.g)),
    Math.min(1, Math.max(0, this.b))
  );
};

function Material(color, diffuse, specular, reflection) {
  this.color = color;
  this.diffuse = diffuse;
  this.specular = specular;
  this.reflection = reflection;
}
function Solid(color, diffuse, specular, reflection) {
  Material.call(this, color, diffuse, specular, reflection);
}
Solid.prototype = Object.create(Material.prototype);
Solid.prototype.constructor = Solid;

function Sphere(center, radius, material) {
  this.center = center;
  this.radius = radius;
  this.material = material;
}
Sphere.prototype.intersect = function (ray) {
  var eo = ray.origin.sub(this.center);
  var v = eo.dot(ray.dir);
  var disc = v * v - eo.dot(eo) + this.radius * this.radius;
  if (disc < 0) return null;
  var root = Math.sqrt(disc);
  var t1 = -v - root;
  var t2 = -v + root;
  if (t2 < 0) return null;
  return t1 > 0 ? t1 : t2;
};
Sphere.prototype.normalAt = function (point) {
  return point.sub(this.center).norm();
};

function Plane(normal, offset, material) {
  this.normal = normal.norm();
  this.offset = offset;
  this.material = material;
}
Plane.prototype.intersect = function (ray) {
  var denom = ray.dir.dot(this.normal);
  if (denom > -1e-6) return null;
  var t = (this.offset - ray.origin.dot(this.normal)) / denom;
  return t > 0 ? t : null;
};
Plane.prototype.normalAt = function () {
  return this.normal;
};

function Light(position, color, intensity) {
  this.position = position;
  this.color = color;
  this.intensity = intensity === undefined ? 1 : intensity;
}

function Scene() {
  this.shapes = [];
  this.lights = [];
}
Scene.prototype.add = function (shape) {
  this.shapes.push(shape);
  return this;
};
Scene.prototype.addLight = function (light) {
  this.lights.push(light);
  return this;
};

function buildScene() {
  var scene = new Scene();
  scene.add(
    new Plane(
      new Vector(0.1, 0.9, -0.5),
      1.2,
      new Solid(new Color(0.9, 0.9, 0.9), 0.6, 0.1, 0.15)
    )
  );
  scene.add(
    new Sphere(
      new Vector(-1.2, 1.4, 2.0),
      1.4,
      new Solid(new Color(0.0, 0.5, 0.5), 0.3, 0.0, 0.25)
    )
  );
  scene.add(
    new Sphere(
      new Vector(1.0, 0.3, 1.0),
      0.5,
      new Solid(new Color(0.9, 0.9, 0.9), 0.1, 0.0, 0.3)
    )
  );
  scene.addLight(
    new Light(new Vector(5, 10, -1), new Color(0.8, 0.8, 0.8), 1.0)
  );
  scene.addLight(
    new Light(new Vector(-3, 5, -15), new Color(0.8, 0.8, 0.8), 0.7)
  );
  return scene;
}

var MAX_DEPTH = 2;
var AMBIENT = 0.12;

function trace(ray, scene, depth) {
  var closest = null;
  var minT = Infinity;
  for (var i = 0; i < scene.shapes.length; i++) {
    var t = scene.shapes[i].intersect(ray);
    if (t !== null && t < minT) {
      minT = t;
      closest = scene.shapes[i];
    }
  }
  if (closest === null) {
    return new Color(0.05, 0.07, 0.1);
  }
  var point = ray.origin.add(ray.dir.scale(minT));
  var normal = closest.normalAt(point);
  var material = closest.material;
  var color = material.color.scale(AMBIENT);
  var viewDir = ray.dir.scale(-1);

  for (var l = 0; l < scene.lights.length; l++) {
    var light = scene.lights[l];
    var toLight = light.position.sub(point);
    var lightDistance = toLight.length();
    var lightDir = toLight.scale(1 / lightDistance);
    var shadowRay = {
      origin: point.add(normal.scale(1e-4)),
      dir: lightDir,
    };
    var blocked = false;
    for (var s = 0; s < scene.shapes.length; s++) {
      var hit = scene.shapes[s].intersect(shadowRay);
      if (hit !== null && hit < lightDistance) {
        blocked = true;
        break;
      }
    }
    if (blocked) continue;
    var lambert = Math.max(0, normal.dot(lightDir));
    if (lambert > 0) {
      color = color.add(
        material.color
          .multiply(light.color)
          .scale(material.diffuse * lambert * light.intensity)
      );
    }
    var halfVec = lightDir.add(viewDir).norm();
    var specular = Math.pow(Math.max(0, normal.dot(halfVec)), 24);
    if (specular > 0.001) {
      var white = new Color(1, 1, 1).multiply(light.color);
      color = color.add(
        white.scale(material.specular * specular * light.intensity)
      );
    }
  }

  if (depth > 0 && material.reflection > 0) {
    var reflectDir = ray.dir
      .sub(normal.scale(2 * normal.dot(ray.dir)))
      .norm();
    var reflected = trace(
      { origin: point.add(normal.scale(1e-4)), dir: reflectDir },
      scene,
      depth - 1
    );
    color = color
      .scale(1 - material.reflection)
      .add(reflected.scale(material.reflection));
  }
  return color;
}

function renderScene(scene, width, height) {
  var origin = new Vector(0, 2, -4);
  var checksum = 0;
  for (var y = 0; y < height; y++) {
    var sy = (y + 0.5) / height - 0.5;
    for (var x = 0; x < width; x++) {
      var sx = (x + 0.5) / width - 0.5;
      var dir = new Vector(sx * 1.4, -sy * 1.4, 1).norm();
      var color = trace({ origin: origin, dir: dir }, scene, MAX_DEPTH).clamp();
      checksum += Math.round(color.r * 255) + Math.round(color.g * 255) + Math.round(color.b * 255);
    }
  }
  return checksum;
}

(function () {
  var scene = buildScene();
  var warm = renderScene(scene, 24, 24);
  var REPS = 2;
  var start = Date.now();
  var checksum = 0;
  for (var i = 0; i < REPS; i++) {
    checksum = renderScene(scene, 100, 100);
  }
  var elapsed = Date.now() - start;
  if (checksum <= 0 || warm <= 0) {
    throw new Error("RayTrace checksum invalido");
  }
  if (typeof console !== "undefined") console.log("BENCH_MS " + elapsed);
})();
