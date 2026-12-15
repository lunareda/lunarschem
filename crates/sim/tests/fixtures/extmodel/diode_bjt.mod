* Generic discrete parts, parameters picked from typical datasheet values.
.MODEL DGEN D (IS=2.52N RS=0.568 N=1.752 CJO=4P M=0.4 TT=20N BV=100 IBV=100U mfg=Generic)
.MODEL QGEN_N NPN (IS=6.7F BF=416 VAF=74 IKF=66.8M RB=10 RC=1 CJE=4.5P CJC=3.6P TF=301P)
.MODEL QGEN_P AKO:QGEN_N PNP (BF=180)
