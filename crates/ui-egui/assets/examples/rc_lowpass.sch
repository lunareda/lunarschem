v {xschem version=3.4.8 file_version=1.2}
G {}
V {}
S {}
E {}
T {RC Low-Pass Filter} -140 -165 0 0 0.35 0.35 {}
N -60 -40 10 -40 {lab=VIN}
N 70 -40 160 -40 {lab=VOUT}
N 120 -40 120 -10 {lab=VOUT}
N 120 50 120 80 {lab=0}
C {lab_pin.sym} -60 -40 0 0 {name=l1 lab=VIN}
C {res.sym} 40 -40 3 0 {name=R1 value=10k m=1}
C {capa.sym} 120 20 0 0 {name=C1 value=100p m=1}
C {gnd.sym} 120 80 0 0 {name=g1 lab=0}
C {lab_pin.sym} 160 -40 0 1 {name=l2 lab=VOUT}
C {devices/vsource.sym} -140 20 0 0 {name=V1 value="dc 0 ac 1 pulse(0 1 0 1n 1n 5u 10u)"}
C {devices/lab_pin.sym} -140 -10 0 0 {name=l3 lab=VIN}
C {devices/gnd.sym} -140 50 0 0 {name=g2 lab=0}
C {devices/code_shown.sym} -140 -110 0 0 {name=SPICE value=".ac dec 20 10 10Meg"}
