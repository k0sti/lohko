import {test,expect} from "bun:test";
import {countdown} from "../camera.ts";

test("the time that is left, the last seconds in the middle, and then the wish",()=>{
 const at=(left:number)=>countdown(left,"Happy New Year!");
 expect(at(9912.4)).toEqual({corner:"2:45:13",middle:""});
 expect(at(59.2)).toEqual({corner:"0:01:00",middle:""});
 expect(at(9.5)).toEqual({corner:"",middle:"10"});
 expect(at(0.1)).toEqual({corner:"",middle:"1"});
 expect(at(0)).toEqual({corner:"",middle:"Happy New Year!"});
 expect(at(-60)).toEqual({corner:"Happy New Year!",middle:""});
 expect(at(-20000)).toEqual({corner:"",middle:""});
});
