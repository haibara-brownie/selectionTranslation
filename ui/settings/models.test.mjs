import assert from "node:assert/strict";
import test from "node:test";
import { draftOf, visible, toggle, refreshed, addManual, normalize } from "./models.ts";
const old = {id:"a", model:"hand", models:["a","b"],apiKey:"fixture", extraBody:"{}"};

test("旧配置全可见，取消草稿不污染原供应商，同名模型互不影响", () => {
  const a=draftOf(old), b=draftOf({...old,id:"b"});
  assert.deepEqual(visible(a),["hand","a","b"]);
  toggle(a,"a",false);
  assert.deepEqual(visible(b),["hand","a","b"]);
  assert.equal(old.visibleModels,undefined);
  assert.deepEqual(a.models,old.models);
});
test("固定清单在刷新、暂缺、重启后保留，新增项不会自动加入",()=>{
  const a=draftOf(old);
  toggle(a,"b",false);
  const next=refreshed(a,["b","new"]);
  assert.deepEqual(visible(next),["hand"]);
  const restart=JSON.parse(JSON.stringify(next));
  assert.deepEqual(visible(refreshed(restart,["new","a"])),["hand","a"]);
  assert.equal(restart.apiKey,old.apiKey);
  assert.equal(restart.extraBody,"{}");
});
test("取消默认项选同供应商第一项，清空不回退，恢复全部跟随新增",()=>{
  const a=draftOf(old);
  toggle(a,"hand",false);
  assert.equal(a.model,"a");
  a.visibleModels=[]; normalize(a);
  assert.equal(a.model,"");
  assert.deepEqual(visible(a),[]);
  addManual(a,"local");
  assert.deepEqual(visible(a),["local"]);
  a.visibleModels=null;
  assert.deepEqual(visible(refreshed(a,["latest"])),["hand","local","latest"]);
});
